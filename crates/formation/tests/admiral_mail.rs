//! Admiral integration tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[path = "support/bare_group.rs"]
mod bare_group;
#[allow(
    dead_code,
    reason = "this crate needs only the terminal and child helpers"
)]
mod support;

use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;

use support::admiral::{
    CAPTAIN, CHIEF, DROP_CARD_SCHEMA, Home, admiral_row, empty_admiral, json_of, refused,
};

#[test]
fn only_the_chief_mails_the_admiral_and_he_reads_and_acknowledges_it() {
    let home = Home::new();
    let send = [
        "send",
        "admiral",
        "--id",
        "a-1",
        "--body",
        "A decision waits.",
    ];
    refused(
        &home.piped(Some(CHIEF), &[&["--room", "trial"][..], &send].concat()),
        "no_roster",
    );
    // A watch mails as its reader, so the chief cannot register one for the admiral either
    // until an applied roster names him chief.
    let watch = |seat| {
        let mut command = home.command(Some(seat));
        command
            .args([
                "watch", "add", "relay", "--room", "trial", "--to", "admiral",
            ])
            .args(["--", "true"]);
        support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(30))
    };
    refused(&watch(CHIEF), "no_roster");

    home.apply_roster("trial");
    let out = home.piped(Some(CAPTAIN), &[&["--room", "trial"][..], &send].concat());
    refused(&out, "admiral_via_chief");
    assert!(String::from_utf8_lossy(&out.stderr).contains("formation request open"));
    assert_eq!(home.ok(CAPTAIN, &["sent"])["total"], 0);
    // A watch mails as its reader, so the captain cannot reach the admiral through one either.
    refused(&watch(CAPTAIN), "admiral_via_chief");
    assert!(watch(CHIEF).status.success());
    // Only adding is the chief's: the admiral's terminal still removes a watch addressed to him.
    let removed = home.terminal_cmd(
        None,
        &[
            "watch", "remove", "relay", "--room", "trial", "--to", "admiral",
        ],
    );
    assert!(removed.status.success(), "{}", removed.stderr);

    let sent = home.ok(CHIEF, &send);
    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["sender"], "chief");
    assert_eq!(messages[0]["receipt"], sent["receipt"]);
    let row = admiral_row(&home.ok(CAPTAIN, &["who"]));
    assert_eq!(
        (&row["unacknowledged"], &row["held"]),
        (&json!(1), &Value::Null)
    );

    let receipt = sent["receipt"].to_string();
    let ack = json_of(&home.terminal(None, &["ack", &receipt]));
    assert_eq!(ack["acknowledged"], sent["receipt"]);
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    let ack_event = home
        .audit()
        .into_iter()
        .find(|event| event["command"] == "mail ack")
        .unwrap();
    assert_eq!(
        (&ack_event["caller"], &ack_event["terminal"]),
        (&json!("admiral"), &json!(true))
    );
}

#[test]
fn stored_admiral_watches_require_current_chief_authority_on_delivery() {
    let home = Home::new();
    let cwd = home
        .database()
        .parent()
        .unwrap()
        .to_str()
        .unwrap()
        .replace('\'', "''");
    // Seed persisted watches directly to match a room upgraded from before `watch add --to
    // admiral` checked `only_the_chief`.
    home.sql(&format!(
        "INSERT INTO watch_set
            (recipient, name, command, cwd, every, state, added_by, added_at, revision)
         VALUES
            ('admiral', 'cap-item', 'printf ''cap-1\\tfrom-captain\\n''', '{cwd}', 10, 'on',
             'captain', 1, 0),
            ('admiral', 'cap-fail', 'printf ''boom\\n'' >&2; exit 1', '{cwd}', 10, 'on',
             'captain', 1, 0),
            ('admiral', 'chief-item', 'printf ''chief-1\\tfrom-chief\\n''', '{cwd}', 10, 'on',
             'chief', 1, 0);"
    ));

    let watch_list = || {
        let mut command = home.command(Some(CAPTAIN));
        command.args(["watch", "list", "--room", "trial", "--json"]);
        let out = support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(30));
        assert!(out.status.success(), "{out:?}");
        let listing: Value = serde_json::from_slice(&out.stdout).unwrap();
        listing["watches"].as_array().unwrap().clone()
    };
    let find_watch = |watches: &[Value], name: &str| {
        watches
            .iter()
            .find(|watch| watch["name"] == name && watch["to"] == "admiral")
            .unwrap()
            .clone()
    };
    let run_pass = |seat: &str, expected: &[&str]| {
        let mut command = home.command(Some(seat));
        command.args(["watch", "run", "--room", "trial"]);
        let mut reader = support::SpawnedChild::spawn(&mut command);
        let watches = reader.until(Duration::from_secs(30), || {
            let watches = watch_list();
            expected
                .iter()
                .all(|name| !find_watch(&watches, name)["last_read"].is_null())
                .then_some(watches)
        });
        let mut stop_cmd = home.command(Some(seat));
        stop_cmd.args(["watch", "stop", "--room", "trial"]);
        let stop = support::SpawnedChild::spawn(&mut stop_cmd).wait_within(Duration::from_secs(30));
        assert!(stop.status.success(), "{stop:?}");
        let finished = reader.wait_within(Duration::from_secs(30));
        assert!(finished.status.success(), "{finished:?}");
        watches
    };
    let failure_count = || {
        let mut command = std::process::Command::new("python3");
        command
            .args([
                "-c",
                "import sqlite3 as s,sys; \
                 print(s.connect(sys.argv[1]).execute('SELECT count(*) FROM watch_failure')\
                 .fetchone()[0])",
            ])
            .arg(home.database());
        let out = support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(30));
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout)
            .unwrap()
            .trim()
            .parse::<i64>()
            .unwrap()
    };

    // Without an applied roster, no stored admiral watch can deliver mail.
    let watches = run_pass(CAPTAIN, &["cap-item", "cap-fail", "chief-item"]);
    for name in ["cap-item", "cap-fail", "chief-item"] {
        let watch = find_watch(&watches, name);
        assert_eq!(watch["last_result"], "refused: no_roster", "{watch}");
        assert_eq!(watch["sent"], 0, "{watch}");
    }
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(failure_count(), 0);

    // Once the roster applies, a captain-run reader blocks non-chief item and failure watches
    // while still delivering the chief-authored watch.
    home.apply_roster("trial");
    home.sql("UPDATE watch_set SET last_read = NULL, last_result = NULL;");
    let watches = run_pass(CAPTAIN, &["cap-item", "cap-fail", "chief-item"]);
    for name in ["cap-item", "cap-fail"] {
        let watch = find_watch(&watches, name);
        assert_eq!(
            watch["last_result"], "refused: admiral_via_chief",
            "{watch}"
        );
        assert_eq!(watch["sent"], 0, "{watch}");
    }
    let chief_watch = find_watch(&watches, "chief-item");
    assert_eq!(chief_watch["last_result"], "ok, 1 item", "{chief_watch}");
    assert_eq!(chief_watch["sent"], 1, "{chief_watch}");
    assert_eq!(failure_count(), 0);
    let messages = json_of(&home.terminal(None, &["inbox"]))["messages"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0]["sender"], "captain");
    assert_eq!(messages[0]["body"], "chief-item | from-chief");

    // Running the reader as the chief still enforces authority on the watch's recorded author.
    home.sql(
        "UPDATE watch_set SET last_read = NULL, last_result = NULL \
          WHERE recipient = 'admiral' AND name IN ('cap-item', 'cap-fail');",
    );
    let watches = run_pass(CHIEF, &["cap-item", "cap-fail"]);
    for name in ["cap-item", "cap-fail"] {
        let watch = find_watch(&watches, name);
        assert_eq!(
            watch["last_result"], "refused: admiral_via_chief",
            "{watch}"
        );
        assert_eq!(watch["sent"], 0, "{watch}");
    }
    assert_eq!(failure_count(), 0);
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Demoting the former chief in a newer roster stops its stored watch from delivering too.
    home.apply_roster_value(
        "trial",
        &json!({
            "version": 2,
            "seats": [
                {"name": "captain", "role": "chief", "host": "codex-desktop"},
                {
                    "name": "chief",
                    "role": "captain",
                    "workspace": "site",
                    "host": "claude-desktop",
                    "reports_to": "captain"
                }
            ],
            "routes": []
        }),
    );
    home.sql(
        "UPDATE watch_set SET command = 'printf ''chief-2\\tafter-demotion\\n''',
                              last_read = NULL, last_result = NULL
          WHERE recipient = 'admiral' AND name = 'chief-item';",
    );
    let watches = run_pass(CAPTAIN, &["chief-item"]);
    let demoted = find_watch(&watches, "chief-item");
    assert_eq!(
        demoted["last_result"], "refused: admiral_via_chief",
        "{demoted}"
    );
    assert_eq!(demoted["sent"], 1, "{demoted}");
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // The admiral's terminal can still remove watches addressed to him.
    for name in ["cap-item", "cap-fail", "chief-item"] {
        let removed = home.terminal_cmd(
            None,
            &[
                "watch", "remove", name, "--room", "trial", "--to", "admiral",
            ],
        );
        assert!(removed.status.success(), "{}", removed.stderr);
    }
    assert!(watch_list().is_empty());
}

#[test]
fn mail_from_the_terminal_is_the_admirals_and_the_hook_says_it_came_from_a_terminal() {
    let home = Home::new();
    let sent = json_of(&home.terminal(
        None,
        &["send", "captain", "--id", "go-1", "--body", "Go ahead."],
    ));
    let event = home.audit().pop().unwrap();
    assert_eq!(
        (&event["command"], &event["caller"]),
        (&json!("mail send"), &json!("admiral"))
    );
    assert_eq!(event["status"], "success");
    assert_eq!(event["target"], sent["receipt"].to_string());
    assert_eq!(
        event["inputs"],
        json!({"to": "redacted", "id": "redacted", "body": "redacted", "reply_to": "absent"})
    );
    let stored = event.to_string();
    assert!(!stored.contains("Go ahead."));
    assert!(!stored.contains("go-1"));
    let events = home.audit().len();
    let history = json_of(&home.terminal(None, &["sent"]));
    assert_eq!(history["total"], 1);
    assert_eq!(home.audit().len(), events, "`mail sent` only reads");
    let original = sent["receipt"].to_string();
    let reply = json_of(&home.terminal(
        None,
        &[
            "send",
            "captain",
            "--id",
            "go-2",
            "--body",
            "Start now.",
            "--re",
            &original,
        ],
    ));
    let reply_event = home.audit().pop().unwrap();
    assert_eq!(
        reply_event["inputs"]["reply_to"],
        json!({"integer": sent["receipt"]})
    );

    let mut hook = home
        .command(None)
        .env("USER", "audit-hook-operator")
        .args(["hook", "--provider", "codex", "--event", "user-prompt"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = json!({
        "session_id": CAPTAIN,
        "hook_event_name": "UserPromptSubmit",
        "prompt": "Check the build.",
        "cwd": "/project",
    });
    serde_json::to_writer(hook.stdin.take().unwrap(), &input).unwrap();
    let out = hook.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let deliveries: Vec<_> = home
        .audit()
        .into_iter()
        .filter(|event| event["command"] == "hook delivery")
        .collect();
    assert_eq!(deliveries.len(), 2);
    for (event, receipt) in deliveries.iter().zip([&sent["receipt"], &reply["receipt"]]) {
        assert_eq!(event["actor"], "audit-hook-operator");
        assert_eq!(event["status"], "success");
        assert_eq!(event["target"], receipt.to_string());
        assert!(event["at"].is_string());
        assert_eq!(
            event["inputs"],
            json!({
                "receipt": {"integer": receipt},
                "provider": {"provider": "codex"},
                "recipient": "redacted",
                "session_id": "redacted",
                "body": "redacted",
            })
        );
        let stored = event.to_string();
        for protected in [
            CAPTAIN,
            "Go ahead.",
            "Start now.",
            "Check the build.",
            "/project",
        ] {
            assert!(!stored.contains(protected), "{stored}");
        }
    }
    let document: Value = serde_json::from_slice(&out.stdout).unwrap();
    let text = document["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();

    let inbox = home.ok(CAPTAIN, &["inbox"]);
    let mail = &inbox["messages"][0];
    assert_eq!(mail["sender"], "admiral");
    assert_eq!(mail["terminal"], true);
    assert_eq!(mail["receipt"], sent["receipt"]);
    let stamp = mail["sent"].as_str().unwrap();
    assert!(
        text.contains(&format!(
            "\nFrom admiral, sent from a terminal at {stamp}, receipt {}, id go-1:\n> Go ahead.",
            sent["receipt"]
        )),
        "{text}"
    );
    let reply_stamp = inbox["messages"][1]["sent"].as_str().unwrap();
    assert!(
        text.ends_with(&format!(
            "\nFrom admiral, sent from a terminal at {reply_stamp}, receipt {}, id go-2:\n\
             In reply to receipt {original}\n> Start now.",
            reply["receipt"]
        )),
        "{text}"
    );

    let mut human = home.command(Some(CAPTAIN));
    human.args(["mail", "--room", "trial", "inbox"]);
    let human = support::on_terminal(human);
    assert!(
        human.stdout.starts_with(&format!("#{}  ", sent["receipt"]))
            && human
                .stdout
                .lines()
                .next()
                .is_some_and(|header| header.contains("  admiral (terminal) → captain  ")
                    && header.ends_with("  id go-1")),
        "{}",
        human.stdout
    );
}

#[test]
fn audit_targets_do_not_retain_protected_seat_names_watch_labels_or_room_paths() {
    let home = Home::new();
    home.ok("audit-join-session", &["join", "protected-seat"]);
    let join = home.audit().pop().unwrap();
    assert_eq!(join["command"], "mail join");
    assert_eq!(join["inputs"], json!({"seat": "redacted"}));
    assert!(join["target"].is_null());
    assert!(!join.to_string().contains("protected-seat"));

    let database = home.database();
    let room = database.parent().unwrap();
    for args in [
        &["add", "protected-label", "--every", "10", "--", "true"][..],
        &["stop"][..],
    ] {
        let out = home
            .command(Some(CHIEF))
            .args(["watch", "--room"])
            .arg(room)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let events = home.audit();
    let add = &events[events.len() - 2];
    let stop = events.last().unwrap();
    assert_eq!(add["command"], "watch add");
    assert_eq!(add["inputs"]["name"], "redacted");
    assert_eq!(stop["command"], "watch stop");
    assert_eq!(stop["inputs"], json!({}));
    for event in [add, stop] {
        assert_eq!(event["status"], "success");
        assert!(event["target"].is_null());
        let stored = event.to_string();
        assert!(!stored.contains("protected-label"));
        assert!(!stored.contains(room.to_str().unwrap()));
    }
}

#[test]
fn a_failed_send_audits_inputs_and_the_error_code_without_the_argument_values() {
    let home = Home::new();
    let out = home.piped(
        Some(CHIEF),
        &[
            "--room",
            "trial",
            "send",
            "secret-recipient",
            "--id",
            "secret-id",
            "--body",
            "private mail body",
        ],
    );
    refused(&out, "unknown_recipient");
    let event = home.audit().pop().unwrap();
    assert_eq!(event["command"], "mail send");
    assert_eq!(event["status"], "failure");
    assert_eq!(event["error_code"], "unknown_recipient");
    assert!(event["target"].is_null());
    assert_eq!(
        event["inputs"],
        json!({"to": "redacted", "id": "redacted", "body": "redacted", "reply_to": "absent"})
    );
    let stored = event.to_string();
    for protected in [
        "secret-recipient",
        "secret-id",
        "private mail body",
        "has not joined",
    ] {
        assert!(!stored.contains(protected), "{stored}");
    }
}

#[test]
fn replies_are_authorized_and_part_of_the_idempotency_key() {
    let home = Home::new();
    let first = home.ok(
        CHIEF,
        &["send", "chief", "--id", "private", "--body", "First."],
    );
    let second = home.ok(
        CHIEF,
        &["send", "captain", "--id", "shared", "--body", "Second."],
    );
    let private = first["receipt"].to_string();
    let shared = second["receipt"].to_string();

    for receipt in [private.as_str(), "9999"] {
        let failure = home.piped(
            Some(CAPTAIN),
            &[
                "--room", "trial", "--json", "send", "chief", "--id", "reply", "--body", "Reply.",
                "--re", receipt,
            ],
        );
        assert_eq!(failure.status.code(), Some(1), "{failure:?}");
        assert!(failure.stdout.is_empty());
        let error: Value = serde_json::from_slice(&failure.stderr).unwrap();
        assert_eq!(error["code"], "invalid_reply_receipt");
    }
    assert_eq!(
        json_of(&home.terminal(None, &["log"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let args = [
        "send", "chief", "--id", "reply", "--body", "Reply.", "--re", &shared,
    ];
    let reply = home.ok(CAPTAIN, &args);
    let receipt = reply["receipt"].to_string();
    home.ok(CHIEF, &["ack", &receipt]);
    assert_eq!(home.ok(CAPTAIN, &args)["receipt"], reply["receipt"]);
    let conflict = home.piped(
        Some(CAPTAIN),
        &[
            "--room", "trial", "--json", "send", "chief", "--id", "reply", "--body", "Reply.",
            "--re", &receipt,
        ],
    );
    let error: Value = serde_json::from_slice(&conflict.stderr).unwrap();
    assert_eq!(error["code"], "message_conflict");
    assert_eq!(
        json_of(&home.terminal(None, &["log"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    json_of(&home.terminal(
        None,
        &[
            "send",
            "captain",
            "--id",
            "admiral-reply",
            "--body",
            "Approved.",
            "--re",
            &private,
        ],
    ));
}

#[test]
fn thread_views_count_only_visible_envelopes_and_keep_their_order() {
    let home = Home::new();
    let other = home.piped(
        Some("observer-session"),
        &["join", "observer", "--room", "trial"],
    );
    assert!(other.status.success(), "{other:?}");
    home.ok(
        CHIEF,
        &[
            "send",
            "captain",
            "--id",
            "first",
            "--body",
            "First line\nMore",
        ],
    );
    home.ok(
        CAPTAIN,
        &[
            "send",
            "observer",
            "--id",
            "second",
            "--body",
            "Hidden from chief",
            "--re",
            "1",
        ],
    );
    home.ok(
        CAPTAIN,
        &["send", "observer", "--id", "plain", "--body", "Unrelated"],
    );
    home.ok(
        "observer-session",
        &[
            "send", "chief", "--id", "last", "--body", "Last", "--re", "2",
        ],
    );
    home.sql("UPDATE messages SET sent = receipt * 10;");
    home.ok(CHIEF, &["ack", "4"]);
    let before = home.snapshot();

    let all = json_of(&home.terminal(None, &["log", "--threads"]));
    assert_eq!(all["total"], 2);
    let thread = &all["threads"][0];
    assert_eq!(thread["count"], 3);
    assert_eq!(thread["latest"], "1970-01-01T00:00:40Z");
    assert_eq!(thread["first_line"], "First line");
    assert_eq!(thread["state"], "acked");
    assert_eq!(thread["seats"], json!(["captain", "chief", "observer"]));
    assert_eq!(all["threads"][1]["count"], 1);
    let limited = json_of(&home.terminal(None, &["log", "--threads", "--limit", "1"]));
    assert_eq!(limited["total"], 2);
    assert_eq!(limited["truncated"], true);
    assert_eq!(limited["threads"], json!([thread]));

    let chief = home.ok(CHIEF, &["log", "--threads"]);
    let visible = &chief["threads"][0];
    assert_eq!(chief["total"], 1);
    assert_eq!(visible["count"], 2);
    assert_eq!(visible["messages"][0]["receipt"], 1);
    assert_eq!(visible["messages"][1]["receipt"], 4);
    for receipt in ["1", "4"] {
        let shown = home.ok(CHIEF, &["show", receipt]);
        assert_eq!(shown["thread"], visible["messages"]);
        assert_eq!(shown["message"]["receipt"].to_string(), receipt);
    }
    home.assert_unchanged(&before);
}

#[test]
fn mail_from_the_previous_schema_reads_as_singletons_and_can_receive_a_reply() {
    let home = Home::new();
    home.ok(
        CHIEF,
        &["send", "captain", "--id", "old-first", "--body", "One"],
    );
    home.ok(
        CHIEF,
        &["send", "captain", "--id", "old-second", "--body", "Two"],
    );
    home.sql(DROP_CARD_SCHEMA);
    home.sql(
        "DROP TABLE room_rule;
         DROP TABLE room_house_subject;
         ALTER TABLE messages DROP COLUMN reply_to;
         PRAGMA user_version = 23;",
    );
    // Restore the WAL companions that a Formation writer leaves in place.
    let database = home.database();
    let store = formation_store::Store::open(database.parent().unwrap()).unwrap();
    store.read().unwrap();

    let files = home.snapshot();
    let before = home.ok(CAPTAIN, &["log", "--threads"]);
    assert_eq!(before["total"], 2);
    assert_eq!(before["threads"][0]["count"], 1);
    assert_eq!(before["threads"][1]["count"], 1);
    assert_eq!(before["threads"][1]["messages"][0]["reply_to"], Value::Null);
    home.assert_unchanged(&files);
    home.ok(
        CAPTAIN,
        &[
            "send", "chief", "--id", "new", "--body", "Three", "--re", "1",
        ],
    );
    let after = home.ok(CAPTAIN, &["log", "--threads"]);
    assert_eq!(after["total"], 2);
    assert_eq!(after["threads"][0]["count"], 2);
    assert_eq!(after["threads"][0]["messages"][0]["body"], "One");
    assert_eq!(after["threads"][0]["messages"][1]["reply_to"], 1);
}

#[test]
fn a_room_from_the_current_release_lists_the_admiral_once_opened() {
    let home = Home::new();
    // Undo the admiral steps, so the file is what release 19 wrote.
    home.sql(DROP_CARD_SCHEMA);
    home.sql(
        "DROP TABLE room_rule;
         DROP TABLE room_house_subject;
         ALTER TABLE messages DROP COLUMN reply_to;
         ALTER TABLE messages DROP COLUMN request_id;
         DROP TABLE room_house_catalog;
         ALTER TABLE room_grant DROP COLUMN origin;
         ALTER TABLE messages DROP COLUMN terminal;
         DELETE FROM seats WHERE name = 'admiral';
         PRAGMA user_version = 19;",
    );

    let who = home.ok(CHIEF, &["who"]);
    assert_eq!(admiral_row(&who), empty_admiral());
    let mut text = home.command(Some(CHIEF));
    text.args(["mail", "--room", "trial", "who"]);
    let text = support::on_terminal(text);
    assert!(text.status.success(), "{}", text.stderr);
    let row: Vec<&str> = text
        .stdout
        .lines()
        .nth(1)
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(row, ["admiral", "-", "-", "0", "0"]);
}

#[test]
fn v2_group_mail_uses_general_operator_mailbox_and_enforces_direct_answer_rule() {
    use cw_testkit::TempRoot;
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = "g-mail";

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
        support::SpawnedChild::spawn(cmd).wait_within(Duration::from_secs(30))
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

    // `mail who` lists `general` (not `admiral`) with `held: null`.
    let who: Value = {
        let mut cmd = cmd_base(Some("sess-0-colonel"));
        cmd.args(["mail", "who", "--group", group, "--json"]);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let rows = who["seats"].as_array().unwrap();
    let gen_row = rows.iter().find(|row| row["name"] == "general").unwrap();
    assert_eq!(gen_row["held"], Value::Null);
    assert!(!rows.iter().any(|row| row["name"] == "admiral"));

    // Colonel mails `general`; terminal reads and acknowledges it.
    let col_sent: Value = {
        let mut cmd = cmd_base(Some("sess-0-colonel"));
        cmd.args([
            "mail",
            "send",
            "general",
            "--group",
            group,
            "--id",
            "col-1",
            "--body",
            "Shift summary.",
            "--json",
        ]);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let receipt = col_sent["receipt"].to_string();
    let ack = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["mail", "ack", &receipt, "--group", group, "--json"]);
        cmd
    }));
    assert_eq!(ack["acknowledged"], col_sent["receipt"]);

    // Lieutenant cannot initiate mail to `general`, nor impersonate `general` via `--as`.
    let mut lt_init_cmd = cmd_base(Some("sess-orbit-lt"));
    lt_init_cmd.args([
        "mail",
        "send",
        "general",
        "--group",
        group,
        "--id",
        "lt-init",
        "--body",
        "Bypassing colonel",
        "--json",
    ]);
    let lt_init = run_bounded(&mut lt_init_cmd);
    refused(&lt_init, "general_via_colonel");

    let mut lt_impersonate_cmd = cmd_base(Some("sess-orbit-lt"));
    lt_impersonate_cmd.args([
        "mail", "inbox", "--group", group, "--as", "general", "--json",
    ]);
    let lt_impersonate = run_bounded(&mut lt_impersonate_cmd);
    refused(&lt_impersonate, "reserved_seat");

    // General asks orbit-lt directly; orbit-lt answers in place with `--re`,
    // and `mail log` sees the thread.
    let question = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args([
            "mail",
            "send",
            "orbit-lt",
            "--group",
            group,
            "--id",
            "gen-q",
            "--body",
            "Is the build green?",
            "--json",
        ]);
        cmd
    }));
    let q_receipt = question["receipt"].to_string();
    let mut ans_cmd = cmd_base(Some("sess-orbit-lt"));
    ans_cmd.args([
        "mail",
        "send",
        "general",
        "--group",
        group,
        "--re",
        &q_receipt,
        "--id",
        "lt-ans",
        "--body",
        "Yes, green on latest main.",
        "--json",
    ]);
    let ans = run_bounded(&mut ans_cmd);
    assert!(ans.status.success(), "{ans:?}");

    let log = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["mail", "log", "--group", group, "--threads", "--json"]);
        cmd
    }));
    assert!(
        log["threads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|thread| thread["count"] == 2),
        "{log}"
    );
}
