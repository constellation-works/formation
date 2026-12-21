//! Admiral integration tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[path = "support/bare_group.rs"]
mod bare_group;
#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use serde_json::{Value, json};

use support::admiral::{
    CAPTAIN, CHIEF, Home, OPEN_REQUEST, code, json_of, refused, terminal_refused,
};

#[test]
fn a_passed_request_lands_in_the_admirals_mailbox_and_terminal_settlement_clears_both() {
    let home = Home::new();
    home.apply_roster("trial");

    // Plain chief mail stays unacknowledged when a passed request is settled.
    home.ok(
        CHIEF,
        &[
            "send",
            "admiral",
            "--id",
            "plain-1",
            "--body",
            "Shift update.",
        ],
    );

    let opened = home.request_ok(CAPTAIN, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["holder"], "chief");

    let passed = home.request_ok(CHIEF, &["pass", id, "--recommend", "a"]);
    assert_eq!(passed["holder"], "admiral");
    assert_eq!(passed["holder_kind"], "admiral");

    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2, "{messages:?}");
    let req_mail: Vec<_> = messages
        .iter()
        .filter(|message| message["body"].as_str().unwrap().contains(id))
        .collect();
    assert_eq!(req_mail.len(), 1, "{messages:?}");
    assert_eq!(req_mail[0]["sender"], "chief");

    let waiting = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--room",
            "trial",
            "--json",
            "list",
            "--waiting",
            "admiral",
        ],
    ));
    let waiting_rows = waiting.as_array().unwrap();
    assert_eq!(waiting_rows.len(), 1);
    assert_eq!(waiting_rows[0]["id"], id);

    // Advising an admiral-held request from a non-chief seat succeeds without mailing admiral.
    home.request_ok(
        CAPTAIN,
        &["advise", id, "--recommend", "b", "--note", "Extra context"],
    );
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Settling from the terminal needs no grant and no `--source`.
    let settled = json_of(&home.terminal_cmd(
        None,
        &[
            "request", "--room", "trial", "--json", "settle", id, "--option", "a",
        ],
    ));
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], "admiral");
    assert_eq!(settled["settlement"]["option"], "a");
    assert_eq!(settled["settlement"]["grant_id"], Value::Null);
    assert_eq!(settled["settlement"]["terminal"], true);
    assert!(settled["settlement"].get("source").is_none());
    assert!(settled["settlement"].get("entered_by").is_none());

    let shown_json =
        json_of(&home.terminal_cmd(None, &["request", "--room", "trial", "--json", "show", id]));
    assert_eq!(shown_json["settlement"]["seat"], "admiral");
    assert_eq!(shown_json["settlement"]["terminal"], true);

    let shown_text = home.terminal_cmd(None, &["request", "--room", "trial", "show", id]);
    assert!(shown_text.status.success(), "{}", shown_text.stderr);
    assert!(
        shown_text
            .stdout
            .contains("settled   a, by admiral (from a terminal) at "),
        "{}",
        shown_text.stdout
    );
    assert!(
        shown_text.stdout.contains("(grant admiral)"),
        "{}",
        shown_text.stdout
    );

    // The request's envelope is gone from the admiral's inbox; plain mail stays.
    let inbox_after = json_of(&home.terminal(None, &["inbox"]));
    let after_messages = inbox_after["messages"].as_array().unwrap();
    assert_eq!(after_messages.len(), 1, "{after_messages:?}");
    assert_eq!(after_messages[0]["id"], "plain-1");

    let log = json_of(&home.terminal(None, &["log"]));
    let messages = log["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 5);
    assert!(
        messages[..4]
            .iter()
            .all(|message| message["request_id"] == id)
    );
    assert_eq!(messages[4]["request_id"], Value::Null);
    let threads = json_of(&home.terminal(None, &["log", "--threads"]));
    assert_eq!(threads["total"], 2);
    assert_eq!(threads["threads"][0]["count"], 4);
    assert_eq!(threads["threads"][1]["count"], 1);

    let waiting_after = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--room",
            "trial",
            "--json",
            "list",
            "--waiting",
            "admiral",
        ],
    ));
    assert_eq!(waiting_after, json!([]));

    // The asker (and bound captain) and bound division's chief each receive one terminal-marked
    // envelope from the admiral.
    for seat in [CAPTAIN, CHIEF] {
        let inbox = home.ok(seat, &["inbox"]);
        let notices: Vec<_> = inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| {
                message["sender"] == "admiral" && message["body"].as_str().unwrap().contains(id)
            })
            .collect();
        assert_eq!(notices.len(), 1, "{seat}: {inbox}");
        assert_eq!(notices[0]["request_id"], id);
        assert_eq!(notices[0]["terminal"], true);
    }

    let settle_event = home
        .audit()
        .into_iter()
        .rev()
        .find(|event| event["command"] == "request settle")
        .unwrap();
    assert_eq!(settle_event["caller"], "admiral");
    assert_eq!(settle_event["terminal"], true);
    assert_eq!(settle_event["target"], id);
}

#[test]
fn request_and_grant_terminal_commands_use_the_only_active_room() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(CAPTAIN, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(CHIEF, &["pass", id]);

    let waiting = home.terminal_cmd(None, &["request", "--json", "list", "--waiting", "admiral"]);
    assert!(waiting.status.success(), "{}", waiting.stderr);
    let requests: Value = serde_json::from_str(&waiting.stdout).unwrap();
    assert_eq!(requests.as_array().unwrap().len(), 1, "{requests}");
    assert_eq!(requests[0]["id"], id);

    let grant = home.terminal_cmd(
        None,
        &[
            "grant",
            "add",
            "--to",
            "chief",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--json",
        ],
    );
    assert!(grant.status.success(), "{}", grant.stderr);
    let grant: Value = serde_json::from_str(&grant.stdout).unwrap();
    assert_eq!(grant["source"], "admiral");
}

#[test]
fn a_non_chief_request_without_a_parent_is_refused_and_retries_once_a_parent_is_set() {
    let home = Home::new();
    let worker = home.piped(
        Some("worker-session"),
        &["join", "worker", "--room", "trial"],
    );
    assert!(worker.status.success(), "{worker:?}");
    let roster = |worker: Value| {
        json!({
            "version": 2,
            "seats": [
                {"name": "chief", "role": "chief", "host": "claude-desktop"},
                {"name": "captain", "role": "captain", "host": "claude-desktop",
                 "workspace": "app", "reports_to": "chief"},
                worker
            ],
            "routes": []
        })
    };
    home.apply_roster_value(
        "trial",
        &roster(json!({"name": "worker", "role": "worker", "host": "headless"})),
    );

    let out = home
        .command(Some("worker-session"))
        .args(["request", "--room", "trial", "--json"])
        .args(OPEN_REQUEST)
        .output()
        .unwrap();
    refused(&out, "request_parent_required");
    let message = String::from_utf8_lossy(&out.stderr);
    assert!(message.contains("reports_to"), "{message}");
    assert_eq!(home.request_ok(CHIEF, &["list"]), json!([]));
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(home.ok(CAPTAIN, &["inbox"])["messages"], json!([]));

    // A parentless worker with its own authority can still open and settle in one step.
    // `--settle` is not routed, so it is not refused for want of a parent.
    let settled = home
        .command(Some("worker-session"))
        .args(["request", "--room", "trial", "--json"])
        .args(OPEN_REQUEST)
        .args(["--settle", "a"])
        .output()
        .unwrap();
    assert_ne!(
        code(&settled.stderr),
        "request_parent_required",
        "{settled:?}"
    );

    home.apply_roster_value(
        "trial",
        &roster(json!({
            "name": "worker", "role": "worker", "host": "headless", "reports_to": "captain"
        })),
    );
    let opened = home.request_ok("worker-session", OPEN_REQUEST);
    assert_eq!(opened["state"], "open");
    assert_eq!(opened["holder"], "captain");
    let inbox = home.ok(CAPTAIN, &["inbox"]);
    assert_eq!(inbox["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
}

#[test]
fn terminal_settlement_refuses_chat_only_admiral_source_flags() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(CAPTAIN, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(CHIEF, &["pass", id]);

    terminal_refused(
        &home.terminal_cmd(
            None,
            &[
                "request",
                "--room",
                "trial",
                "--json",
                "settle",
                id,
                "--option",
                "a",
                "--admiral",
                "--source",
                "chief chat 12:00",
            ],
        ),
        "source_from_terminal",
    );

    let still_open = home.request_ok(CHIEF, &["show", id]);
    assert_eq!(still_open["state"], "open");
    assert_eq!(still_open["holder"], "admiral");
    let inbox = json_of(&home.terminal(None, &["inbox"]));
    assert_eq!(inbox["messages"].as_array().unwrap().len(), 1);
}

#[test]
fn chat_settlement_from_a_joined_seat_keeps_source_and_clears_the_admirals_inbox() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(CAPTAIN, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(CHIEF, &["pass", id]);
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let settled = home.request_ok(
        CHIEF,
        &[
            "settle",
            id,
            "--option",
            "b",
            "--admiral",
            "--source",
            "chief chat 14:00",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "admiral");
    assert_eq!(settled["settlement"]["source"], "chief chat 14:00");
    assert_eq!(settled["settlement"]["entered_by"], "chief");
    assert!(settled["settlement"].get("terminal").is_none());

    let shown = home.terminal_cmd(None, &["request", "--room", "trial", "show", id]);
    assert!(shown.status.success(), "{}", shown.stderr);
    assert!(shown.stdout.contains("source    chief chat 14:00"));
    assert!(shown.stdout.contains("entered   chief"));
    assert!(!shown.stdout.contains("from a terminal"));

    // Settling through chat also clears the admiral's inbox envelope and waiting queue.
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(
        home.request_ok(CHIEF, &["list", "--waiting", "admiral"]),
        json!([])
    );

    let captain_inbox = home.ok(CAPTAIN, &["inbox"]);
    let notice = &captain_inbox["messages"][0];
    assert_eq!(notice["sender"], "admiral");
    assert!(notice.get("terminal").is_none());
}

#[test]
fn terminal_reopen_overturns_a_seats_settlement_and_mails_both_seats() {
    let home = Home::new();
    home.apply_roster("trial");

    // The reopen mail's next receipt would be 4, so this prior admiral delivery
    // forces the collision-safe allocator to choose a later ID.
    json_of(&home.terminal(
        None,
        &[
            "send",
            "captain",
            "--id",
            "request-4",
            "--body",
            "Existing request ID.",
        ],
    ));

    // Grant design to chief from the terminal, then let chief settle captain's request.
    json_of(&home.terminal_cmd(
        None,
        &[
            "grant",
            "add",
            "--room",
            "trial",
            "--to",
            "chief",
            "--class",
            "design",
            "--workspace",
            "all",
            "--json",
        ],
    ));
    let opened = home.request_ok(CAPTAIN, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(CHIEF, &["settle", id, "--option", "a"]);

    let reopened = json_of(&home.terminal_cmd(
        None,
        &["request", "--room", "trial", "--json", "reopen", id],
    ));
    assert_eq!(reopened["state"], "open");
    assert_eq!(reopened["holder"], "admiral");
    assert_eq!(reopened["overturned"][0]["seat"], "chief");
    assert_eq!(reopened["overturned"][0]["option"], "a");

    let waiting = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--room",
            "trial",
            "--json",
            "list",
            "--waiting",
            "admiral",
        ],
    ));
    assert_eq!(waiting.as_array().unwrap().len(), 1, "{waiting}");
    assert_eq!(waiting[0]["id"], id);

    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let request_mail: Vec<_> = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["request_id"] == id)
        .collect();
    assert_eq!(request_mail.len(), 1, "{inbox}");
    assert_eq!(request_mail[0]["sender"], "admiral");
    assert_eq!(request_mail[0]["terminal"], true);
    assert_ne!(request_mail[0]["id"], "request-4");

    for seat_session in [CAPTAIN, CHIEF] {
        let inbox = home.ok(seat_session, &["inbox"]);
        let reopened_mail: Vec<_> = inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| {
                message["sender"] == "admiral"
                    && message["body"].as_str().unwrap().contains("reopened")
                    && message["body"].as_str().unwrap().contains(id)
            })
            .collect();
        assert_eq!(reopened_mail.len(), 1, "{seat_session}: {inbox}");
        assert_eq!(reopened_mail[0]["terminal"], true);
    }

    let settled_again = json_of(&home.terminal_cmd(
        None,
        &[
            "request", "--room", "trial", "--json", "settle", id, "--option", "b",
        ],
    ));
    assert_eq!(settled_again["state"], "settled");
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    let waiting_after = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--room",
            "trial",
            "--json",
            "list",
            "--waiting",
            "admiral",
        ],
    ));
    assert_eq!(waiting_after, json!([]));

    let reopen_event = home
        .audit()
        .into_iter()
        .rev()
        .find(|event| event["command"] == "request reopen")
        .unwrap();
    assert_eq!(reopen_event["caller"], "admiral");
    assert_eq!(reopen_event["terminal"], true);
    assert_eq!(reopen_event["target"], id);
}

#[test]
fn joined_seat_reopen_returns_the_request_to_the_admiral_inbox() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(CAPTAIN, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    let settled = home.request_ok(
        CHIEF,
        &[
            "settle",
            id,
            "--option",
            "a",
            "--admiral",
            "--source",
            "chief chat",
        ],
    );
    assert_eq!(settled["settlement"]["source"], "chief chat");

    let reopened = home.request_ok(CHIEF, &["reopen", id, "--admiral"]);
    assert_eq!(reopened["state"], "open");
    assert_eq!(reopened["holder"], "admiral");
    assert_eq!(reopened["overturned"].as_array().unwrap().len(), 1);
    assert_eq!(reopened["overturned"][0]["source"], "chief chat");
    assert_eq!(reopened["overturned"][0]["entered_by"], "chief");

    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let request_mail: Vec<_> = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["request_id"] == id)
        .collect();
    assert_eq!(request_mail.len(), 1, "{inbox}");
    assert_eq!(request_mail[0]["sender"], "admiral");
    assert!(request_mail[0].get("terminal").is_none());

    let waiting = home.request_ok(CHIEF, &["list", "--waiting", "admiral"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1, "{waiting}");
    assert_eq!(waiting[0]["id"], id);

    let asker_inbox = home.ok(CAPTAIN, &["inbox"]);
    let reopened_mail: Vec<_> = asker_inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| {
            message["sender"] == "admiral"
                && message["body"].as_str().unwrap().contains("reopened")
                && message["body"].as_str().unwrap().contains(id)
        })
        .collect();
    assert_eq!(reopened_mail.len(), 1, "{asker_inbox}");
    assert!(reopened_mail[0].get("terminal").is_none());

    let settled_again = json_of(&home.terminal_cmd(
        None,
        &[
            "request", "--room", "trial", "--json", "settle", id, "--option", "b",
        ],
    ));
    assert_eq!(settled_again["state"], "settled");
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(
        home.request_ok(CHIEF, &["list", "--waiting", "admiral"]),
        json!([])
    );
}

#[test]
fn v2_general_operator_settles_reopens_and_clears_general_mailbox() {
    use cw_testkit::TempRoot;
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = "g-op";

    let cmd_base = |session: Option<&str>| {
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
        cmd
    };

    let seats = [
        RosterSeat {
            name: "0-colonel".to_owned(),
            role: "colonel".to_owned(),
            workspace: None,
            workspaces: Vec::new(),
            reports_to: Some("general".to_owned()),
            model: None,
            effort: None,
            record: None,
        },
        RosterSeat {
            name: "orbit-lt".to_owned(),
            role: "lieutenant".to_owned(),
            workspace: Some("orbit".to_owned()),
            workspaces: Vec::new(),
            reports_to: Some("0-colonel".to_owned()),
            model: None,
            effort: None,
            record: None,
        },
    ];
    let run_bounded = |cmd: &mut std::process::Command| {
        support::SpawnedChild::spawn(cmd).wait_within(std::time::Duration::from_secs(30))
    };

    bare_group::open(&home, group);
    for entry in &seats {
        let mut cmd = cmd_base(Some(&format!("sess-{}", entry.name)));
        cmd.args([
            "--cli-version",
            "2",
            "mail",
            "join",
            &entry.name,
            "--group",
            group,
        ]);
        let out = run_bounded(&mut cmd);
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

    // Lieutenant opens a request; colonel passes it to `general`.
    let opened: Value = {
        let mut cmd = cmd_base(Some("sess-orbit-lt"));
        cmd.args(["request", "--group", group, "--json"])
            .args(OPEN_REQUEST);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let id = opened["id"].as_str().unwrap().to_owned();
    let passed: Value = {
        let mut cmd = cmd_base(Some("sess-0-colonel"));
        cmd.args([
            "request",
            "--group",
            group,
            "--json",
            "pass",
            &id,
            "--recommend",
            "a",
        ]);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(passed["holder"], "general");
    assert_eq!(passed["holder_kind"], "general");

    // Waiting list and general inbox both show the escalated request.
    let waiting = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args([
            "request",
            "--group",
            group,
            "--json",
            "list",
            "--waiting",
            "general",
        ]);
        cmd
    }));
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["id"], id);

    let inbox_before = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        cmd
    }));
    assert_eq!(inbox_before["messages"].as_array().unwrap().len(), 1);

    // Colonel records an operator decision using `--general` alias, clearing general's inbox.
    let settled: Value = {
        let mut cmd = cmd_base(Some("sess-0-colonel"));
        cmd.args([
            "request",
            "--group",
            group,
            "--json",
            "settle",
            &id,
            "--option",
            "a",
            "--general",
            "--source",
            "operator chat",
        ]);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], "general");
    assert_eq!(settled["settlement"]["entered_by"], "0-colonel");
    assert_eq!(settled["settlement"]["source"], "operator chat");

    let inbox_after_settle = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        cmd
    }));
    assert_eq!(inbox_after_settle["messages"], json!([]));

    // General reopens from a terminal, returning the request to `general`.
    let reopened = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["request", "--group", group, "--json", "reopen", &id]);
        cmd
    }));
    assert_eq!(reopened["state"], "open");
    assert_eq!(reopened["holder"], "general");
    assert_eq!(reopened["holder_kind"], "general");
}
