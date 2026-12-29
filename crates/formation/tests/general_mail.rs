//! General integration tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[allow(
    dead_code,
    reason = "this crate needs only the terminal and child helpers"
)]
mod support;

use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;

use support::general::{COLONEL, Home, LIEUTENANT, general_row, json_of, refused};
use support::{bare_group, staffed};

#[test]
fn only_the_colonel_mails_the_general_and_he_reads_and_acknowledges_it() {
    let home = Home::new();
    let send = [
        "send",
        "general",
        "--id",
        "a-1",
        "--body",
        "A decision waits.",
    ];
    refused(
        &home.piped(Some(COLONEL), &[&["--group", "trial"][..], &send].concat()),
        "no_roster",
    );
    // A watch mails as its reader, so the colonel cannot register one for the general either
    // until an applied roster names him colonel.
    let watch = |seat| {
        let mut command = home.command(Some(seat));
        command
            .args([
                "watch", "add", "relay", "--group", "trial", "--to", "general",
            ])
            .args(["--", "true"]);
        support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(30))
    };
    refused(&watch(COLONEL), "no_roster");

    home.apply_roster("trial");
    let out = home.piped(
        Some(LIEUTENANT),
        &[&["--group", "trial"][..], &send].concat(),
    );
    refused(&out, "general_via_colonel");
    assert!(String::from_utf8_lossy(&out.stderr).contains("formation request open"));
    assert_eq!(home.ok(LIEUTENANT, &["sent"])["total"], 0);
    // A watch mails as its reader, so the lieutenant cannot reach the general through one either.
    refused(&watch(LIEUTENANT), "general_via_colonel");
    assert!(watch(COLONEL).status.success());
    // Only adding is the colonel's: the general's terminal still removes a watch addressed to him.
    let removed = home.terminal_cmd(
        None,
        &[
            "watch", "remove", "relay", "--group", "trial", "--to", "general",
        ],
    );
    assert!(removed.status.success(), "{}", removed.stderr);

    let sent = home.ok(COLONEL, &send);
    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["sender"], "colonel");
    assert_eq!(messages[0]["receipt"], sent["receipt"]);
    let row = general_row(&home.ok(LIEUTENANT, &["who"]));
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
        (&json!("general"), &json!(true))
    );
}

#[test]
fn a_terminal_watch_remove_to_a_seat_takes_the_sole_group_that_is_not_closed() {
    let home = Home::new();
    home.apply_roster("trial");
    let mut add = home.command(Some(COLONEL));
    add.args([
        "watch", "add", "relay", "--group", "trial", "--to", "general",
    ])
    .args(["--", "true"]);
    let added = support::SpawnedChild::spawn(&mut add).wait_within(Duration::from_secs(30));
    assert!(added.status.success(), "{added:?}");

    // No `--group`, `FORMATION_GROUP` or session: the terminal's group is the one not closed.
    let removed = home.terminal_cmd(None, &["watch", "remove", "relay", "--to", "general"]);
    assert!(removed.status.success(), "{}", removed.stderr);

    let mut list = home.command(Some(LIEUTENANT));
    list.args(["watch", "list", "--group", "trial", "--json"]);
    let out = support::SpawnedChild::spawn(&mut list).wait_within(Duration::from_secs(30));
    assert!(out.status.success(), "{out:?}");
    let listing: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listing["watches"], json!([]), "{listing}");
}

#[test]
fn stored_general_watches_require_current_colonel_authority_on_delivery() {
    let home = Home::new();
    let cwd = home
        .database()
        .parent()
        .unwrap()
        .to_str()
        .unwrap()
        .replace('\'', "''");
    // Seed persisted watches directly to match a group upgraded from before `watch add --to
    // general` checked `only_the_colonel`.
    home.sql(&format!(
        "INSERT INTO group_watch_set
            (group_id, recipient, name, command, cwd, every, state, added_by, added_at, revision)
         VALUES
            ('trial', 'general', 'cap-item', 'printf ''cap-1\\tfrom-lieutenant\\n''', '{cwd}', 10,
             'on', 'lieutenant', 1, 0),
            ('trial', 'general', 'cap-fail', 'printf ''boom\\n'' >&2; exit 1', '{cwd}', 10,
             'on', 'lieutenant', 1, 0),
            ('trial', 'general', 'colonel-item', 'printf ''colonel-1\\tfrom-colonel\\n''',
             '{cwd}', 10, 'on', 'colonel', 1, 0);"
    ));

    let watch_list = || {
        let mut command = home.command(Some(LIEUTENANT));
        command.args(["watch", "list", "--group", "trial", "--json"]);
        let out = support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(30));
        assert!(out.status.success(), "{out:?}");
        let listing: Value = serde_json::from_slice(&out.stdout).unwrap();
        listing["watches"].as_array().unwrap().clone()
    };
    let find_watch = |watches: &[Value], name: &str| {
        watches
            .iter()
            .find(|watch| watch["name"] == name && watch["to"] == "general")
            .unwrap()
            .clone()
    };
    let run_pass = |seat: &str, expected: &[&str]| {
        let mut command = home.command(Some(seat));
        command
            .env("FORMATION_FIXTURE_CLOCK", home.dir())
            .args(["watch", "run", "--group", "trial"]);
        let mut reader = support::SpawnedChild::spawn(&mut command);
        let watches = reader.until(Duration::from_secs(30), || {
            let watches = watch_list();
            expected
                .iter()
                .all(|name| !find_watch(&watches, name)["last_read"].is_null())
                .then_some(watches)
        });
        let mut stop_cmd = home.command(Some(seat));
        stop_cmd.args(["watch", "stop", "--group", "trial"]);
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
                 print(s.connect(sys.argv[1]).execute('SELECT count(*) FROM group_watch_failure')\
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

    // Without an applied roster, no stored general watch can deliver mail.
    let watches = run_pass(LIEUTENANT, &["cap-item", "cap-fail", "colonel-item"]);
    for name in ["cap-item", "cap-fail", "colonel-item"] {
        let watch = find_watch(&watches, name);
        assert_eq!(watch["last_result"], "refused: no_roster", "{watch}");
        assert_eq!(watch["sent"], 0, "{watch}");
    }
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(failure_count(), 0);

    // Once the roster applies, a lieutenant-run reader blocks non-colonel item and failure watches
    // while still delivering the colonel-authored watch.
    home.apply_roster("trial");
    home.sql("UPDATE group_watch_set SET last_read = NULL, last_result = NULL;");
    let watches = run_pass(LIEUTENANT, &["cap-item", "cap-fail", "colonel-item"]);
    for name in ["cap-item", "cap-fail"] {
        let watch = find_watch(&watches, name);
        assert_eq!(
            watch["last_result"], "refused: general_via_colonel",
            "{watch}"
        );
        assert_eq!(watch["sent"], 0, "{watch}");
    }
    let colonel_watch = find_watch(&watches, "colonel-item");
    assert_eq!(
        colonel_watch["last_result"], "ok, 1 item",
        "{colonel_watch}"
    );
    assert_eq!(colonel_watch["sent"], 1, "{colonel_watch}");
    assert_eq!(failure_count(), 0);
    let messages = json_of(&home.terminal(None, &["inbox"]))["messages"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0]["sender"], "lieutenant");
    assert_eq!(messages[0]["body"], "colonel-item | from-colonel");

    // Running the reader as the colonel still enforces authority on the watch's recorded author.
    home.sql(
        "UPDATE group_watch_set SET last_read = NULL, last_result = NULL \
          WHERE recipient = 'general' AND name IN ('cap-item', 'cap-fail');",
    );
    let watches = run_pass(COLONEL, &["cap-item", "cap-fail"]);
    for name in ["cap-item", "cap-fail"] {
        let watch = find_watch(&watches, name);
        assert_eq!(
            watch["last_result"], "refused: general_via_colonel",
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

    // Demoting the former colonel in a newer roster stops its stored watch from delivering too.
    home.apply_roster_value(
        "trial",
        &json!({
            "version": 2,
            "seats": [
                {"name": "lieutenant", "role": "colonel", "host": "codex-desktop"},
                {
                    "name": "colonel",
                    "role": "lieutenant",
                    "workspace": "site",
                    "host": "claude-desktop",
                    "reports_to": "lieutenant"
                }
            ],
            "routes": []
        }),
    );
    home.sql(
        "UPDATE group_watch_set SET command = 'printf ''colonel-2\\tafter-demotion\\n''',
                              last_read = NULL, last_result = NULL
          WHERE recipient = 'general' AND name = 'colonel-item';",
    );
    let watches = run_pass(LIEUTENANT, &["colonel-item"]);
    let demoted = find_watch(&watches, "colonel-item");
    assert_eq!(
        demoted["last_result"], "refused: general_via_colonel",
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

    // The general's terminal can still remove watches addressed to him.
    for name in ["cap-item", "cap-fail", "colonel-item"] {
        let removed = home.terminal_cmd(
            None,
            &[
                "watch", "remove", name, "--group", "trial", "--to", "general",
            ],
        );
        assert!(removed.status.success(), "{}", removed.stderr);
    }
    assert!(watch_list().is_empty());
}

#[test]
fn mail_from_the_terminal_is_the_generals_and_the_hook_says_it_came_from_a_terminal() {
    let home = Home::new();
    let sent = json_of(&home.terminal(
        None,
        &["send", "lieutenant", "--id", "go-1", "--body", "Go ahead."],
    ));
    let event = home.audit().pop().unwrap();
    assert_eq!(
        (&event["command"], &event["caller"]),
        (&json!("mail send"), &json!("general"))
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
            "lieutenant",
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
        "session_id": LIEUTENANT,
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
            LIEUTENANT,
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

    let inbox = home.ok(LIEUTENANT, &["inbox"]);
    let mail = &inbox["messages"][0];
    assert_eq!(mail["sender"], "general");
    assert_eq!(mail["terminal"], true);
    assert_eq!(mail["receipt"], sent["receipt"]);
    let stamp = mail["sent"].as_str().unwrap();
    assert!(
        text.contains(&format!(
            "\nFrom general, sent from a terminal at {stamp}, receipt {}, id go-1:\n> Go ahead.",
            sent["receipt"]
        )),
        "{text}"
    );
    let reply_stamp = inbox["messages"][1]["sent"].as_str().unwrap();
    assert!(
        text.ends_with(&format!(
            "\nFrom general, sent from a terminal at {reply_stamp}, receipt {}, id go-2:\n\
             In reply to receipt {original}\n> Start now.",
            reply["receipt"]
        )),
        "{text}"
    );

    let mut human = home.command(Some(LIEUTENANT));
    human.args(["mail", "--group", "trial", "inbox"]);
    let human = support::on_terminal(human);
    assert!(
        human.stdout.starts_with(&format!("#{}  ", sent["receipt"]))
            && human.stdout.lines().next().is_some_and(|header| header
                .contains("  general (terminal) → lieutenant  ")
                && header.ends_with("  id go-1")),
        "{}",
        human.stdout
    );
}

#[test]
fn audit_targets_do_not_retain_protected_seat_names_or_watch_labels() {
    let home = Home::new();
    home.ok("audit-join-session", &["join", "protected-seat"]);
    let join = home.audit().pop().unwrap();
    assert_eq!(join["command"], "mail join");
    assert_eq!(join["inputs"], json!({"seat": "redacted"}));
    assert!(join["target"].is_null());
    assert!(!join.to_string().contains("protected-seat"));

    for args in [
        &["add", "protected-label", "--every", "10", "--", "true"][..],
        &["stop"][..],
    ] {
        let out = home
            .command(Some(COLONEL))
            .args(["watch", "--group", "trial"])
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
    }
}

#[test]
fn a_failed_send_audits_inputs_and_the_error_code_without_the_argument_values() {
    let home = Home::new();
    let out = home.piped(
        Some(COLONEL),
        &[
            "--group",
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
        COLONEL,
        &["send", "colonel", "--id", "private", "--body", "First."],
    );
    let second = home.ok(
        COLONEL,
        &["send", "lieutenant", "--id", "shared", "--body", "Second."],
    );
    let private = first["receipt"].to_string();
    let shared = second["receipt"].to_string();

    for receipt in [private.as_str(), "9999"] {
        let failure = home.piped(
            Some(LIEUTENANT),
            &[
                "--group", "trial", "--json", "send", "colonel", "--id", "reply", "--body",
                "Reply.", "--re", receipt,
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
        "send", "colonel", "--id", "reply", "--body", "Reply.", "--re", &shared,
    ];
    let reply = home.ok(LIEUTENANT, &args);
    let receipt = reply["receipt"].to_string();
    home.ok(COLONEL, &["ack", &receipt]);
    assert_eq!(home.ok(LIEUTENANT, &args)["receipt"], reply["receipt"]);
    let conflict = home.piped(
        Some(LIEUTENANT),
        &[
            "--group", "trial", "--json", "send", "colonel", "--id", "reply", "--body", "Reply.",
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
            "lieutenant",
            "--id",
            "general-reply",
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
        &["join", "observer", "--group", "trial"],
    );
    assert!(other.status.success(), "{other:?}");
    home.ok(
        COLONEL,
        &[
            "send",
            "lieutenant",
            "--id",
            "first",
            "--body",
            "First line\nMore",
        ],
    );
    home.ok(
        LIEUTENANT,
        &[
            "send",
            "observer",
            "--id",
            "second",
            "--body",
            "Hidden from colonel",
            "--re",
            "1",
        ],
    );
    home.ok(
        LIEUTENANT,
        &["send", "observer", "--id", "plain", "--body", "Unrelated"],
    );
    home.ok(
        "observer-session",
        &[
            "send", "colonel", "--id", "last", "--body", "Last", "--re", "2",
        ],
    );
    home.sql("UPDATE group_message SET sent = receipt * 10;");
    home.ok(COLONEL, &["ack", "4"]);
    let before = home.snapshot();

    let all = json_of(&home.terminal(None, &["log", "--threads"]));
    assert_eq!(all["total"], 2);
    let thread = &all["threads"][0];
    assert_eq!(thread["count"], 3);
    assert_eq!(thread["latest"], "1970-01-01T00:00:40Z");
    assert_eq!(thread["first_line"], "First line");
    assert_eq!(thread["state"], "acked");
    assert_eq!(
        thread["seats"],
        json!(["colonel", "lieutenant", "observer"])
    );
    assert_eq!(all["threads"][1]["count"], 1);
    let limited = json_of(&home.terminal(None, &["log", "--threads", "--limit", "1"]));
    assert_eq!(limited["total"], 2);
    assert_eq!(limited["truncated"], true);
    assert_eq!(limited["threads"], json!([thread]));

    let colonel = home.ok(COLONEL, &["log", "--threads"]);
    let visible = &colonel["threads"][0];
    assert_eq!(colonel["total"], 1);
    assert_eq!(visible["count"], 2);
    assert_eq!(visible["messages"][0]["receipt"], 1);
    assert_eq!(visible["messages"][1]["receipt"], 4);
    for receipt in ["1", "4"] {
        let shown = home.ok(COLONEL, &["show", receipt]);
        assert_eq!(shown["thread"], visible["messages"]);
        assert_eq!(shown["message"]["receipt"].to_string(), receipt);
    }
    home.assert_unchanged(&before);
}

#[test]
fn group_mail_uses_general_operator_mailbox_and_enforces_direct_answer_rule() {
    use cw_testkit::TempRoot;
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = "g-mail";

    let cmd_base = |session: Option<&str>| {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", &home)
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
        cmd.args(["mail", "join", &entry.name, "--group", group]);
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

    // `mail who` lists `general` with `held: null`.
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

#[test]
fn a_session_leaves_only_its_own_seat_outside_the_roster_and_then_joins_elsewhere() {
    let home = Home::new();
    home.apply_roster("trial");
    staffed::join(&home.dir(), "trial", "stray", Some("stray-session"));
    staffed::join(&home.dir(), "other", "keeper", Some("keeper-session"));
    let run = |session: &str, args: &[&str]| {
        let mut command = home.command(Some(session));
        command.args(args).env("FORMATION_FORMAT", "json");
        support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10))
    };
    let ok = |session: &str, args: &[&str]| -> Value {
        let out = run(session, args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let refused = |session: &str, args: &[&str], code: &str, text: &str| {
        let out = run(session, args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{error}");
        assert!(error["error"].as_str().unwrap().contains(text), "{error}");
    };
    let leave = ["mail", "leave"];
    let move_on = ["mail", "join", "stray", "--group", "other"];

    refused(
        "stray-session",
        &move_on,
        "cross_group_conflict",
        "formation mail leave",
    );
    refused(LIEUTENANT, &leave, "seat_on_roster", "seat lieutenant");
    for args in [
        &["mail", "leave", "--as", "stray"][..],
        &["mail", "leave", "--as", "lieutenant", "--group", "trial"],
    ] {
        let out = run("keeper-session", args);
        assert!(!out.status.success(), "{args:?}: {out:?}");
    }
    // `--as` may name the session's own seat, a matching no-op as `mail join` accepts it.
    let kept = ok("keeper-session", &["mail", "leave", "--as", "keeper"]);
    assert_eq!(kept, json!({"group": "other", "seat": "keeper"}));
    // With no session, a terminal refuses `mail leave`, with or without `--as` naming a seat.
    for args in [&["leave"][..], &["leave", "--as", "stray"]] {
        let terminal = home.terminal(None, args);
        assert!(!terminal.status.success(), "{args:?}: {}", terminal.stderr);
        assert!(
            terminal.stderr.contains("\"unauthorized_session\""),
            "{args:?}: {}",
            terminal.stderr
        );
    }
    // A session replaced on a roster seat holds nothing, and its successor keeps the seat.
    ok(
        "successor-session",
        &["mail", "join", "lieutenant", "--group", "trial"],
    );
    let in_trial = ["mail", "leave", "--group", "trial"];
    refused(
        LIEUTENANT,
        &in_trial,
        "unauthorized_session",
        "the group's colonel settles who holds it",
    );
    refused(
        "successor-session",
        &leave,
        "seat_on_roster",
        "its colonel hands it over",
    );
    ok("stray-session", &["watch", "add", "ci", "--", "true"]);
    refused(
        "stray-session",
        &leave,
        "seat_obligations",
        "watches targeting seat: ci",
    );
    let removed = run("stray-session", &["watch", "remove", "ci"]);
    assert!(removed.status.success(), "{removed:?}");
    refused(
        "stray-session",
        &["mail", "leave", "--as", "lieutenant"],
        "unauthorized_session",
        "not `lieutenant`",
    );

    let left = ok("stray-session", &leave);
    assert_eq!(left, json!({"group": "trial", "seat": "stray"}));
    let event = home.audit().pop().unwrap();
    assert_eq!(
        (&event["command"], &event["target"], &event["status"]),
        (&json!("mail leave"), &json!("stray"), &json!("success"))
    );
    assert!(!run("stray-session", &leave).status.success());

    assert_eq!(ok("stray-session", &move_on)["group"], "other");
    // The seat kept its history: joined, left and joined again.
    let again = ok(
        "next-session",
        &["mail", "join", "stray", "--group", "trial"],
    );
    assert_eq!(again["generation"], 3);
}

#[test]
fn leaving_a_recently_active_seat_reports_away_and_preserves_history() {
    use formation_store::contract::SeatHistoryEvent;
    use formation_store::{GroupId, HomeStore};

    let home = Home::new();
    let home_dir = home.dir();
    let gid = GroupId::try_new("trial").unwrap();
    let run_as = |env_key: &str, session: &str, args: &[&str]| {
        let mut command = home.command(None);
        command
            .env(env_key, session)
            .args(args)
            .env("FORMATION_FORMAT", "json");
        support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10))
    };
    let ok_as = |env_key: &str, session: &str, args: &[&str]| -> Value {
        let out = run_as(env_key, session, args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let who_row = |seat: &str| -> Value {
        home.ok(COLONEL, &["who"])["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == seat)
            .cloned()
            .unwrap()
    };

    for (provider, env_key, seat, before_state) in [
        (
            "claude",
            "CLAUDE_CODE_SESSION_ID",
            "stray-claude",
            "working",
        ),
        ("codex", "CODEX_THREAD_ID", "stray-codex", "working"),
        (
            "antigravity",
            "ANTIGRAVITY_CONVERSATION_ID",
            "stray-antigravity",
            "working",
        ),
        ("unhooked", "CODEX_THREAD_ID", "stray-unhooked", "listening"),
    ] {
        let session = format!("sess-{seat}");
        ok_as(
            env_key,
            &session,
            &["mail", "join", seat, "--group", "trial"],
        );

        if provider == "unhooked" {
            ok_as(env_key, &session, &["mail", "who", "--group", "trial"]);
        } else {
            let input = if provider == "antigravity" {
                json!({
                    "conversationId": session,
                    "invocationNum": 0,
                    "workspacePaths": ["/project"],
                })
            } else {
                json!({
                    "session_id": session,
                    "hook_event_name": "UserPromptSubmit",
                    "prompt": "Check the build.",
                    "cwd": "/project",
                })
            };
            let mut hook = home.command(None);
            hook.env(env_key, &session).args([
                "hook",
                "--provider",
                provider,
                "--event",
                "user-prompt",
            ]);
            let out =
                support::output_with_input(&mut hook, &home_dir, input.to_string().as_bytes());
            assert!(out.status.success(), "{provider}: {out:?}");
        }

        let before = who_row(seat);
        assert_eq!(before["held"], true, "{provider}: {before}");
        assert_eq!(
            before["recipient_state"], before_state,
            "{provider}: {before}"
        );
        assert!(before["seen"].is_string(), "{provider}: {before}");

        let left = ok_as(env_key, &session, &["mail", "leave", "--group", "trial"]);
        assert_eq!(left, json!({"group": "trial", "seat": seat}));

        let after_who = who_row(seat);
        assert_eq!(after_who["held"], false, "{provider}: {after_who}");
        assert_eq!(
            after_who["recipient_state"], "away",
            "{provider}: {after_who}"
        );
        assert_eq!(after_who["seen"], Value::Null, "{provider}: {after_who}");

        let msg_id = format!("after-leave-{provider}");
        let after_send = home.ok(
            COLONEL,
            &["send", seat, "--id", &msg_id, "--body", "Anyone home?"],
        );
        assert_eq!(after_send["held"], false, "{provider}: {after_send}");
        assert_eq!(
            after_send["recipient_state"], "away",
            "{provider}: {after_send}"
        );
        assert_eq!(
            after_send["recipient_seen"],
            Value::Null,
            "{provider}: {after_send}"
        );

        let history = HomeStore::open(&home_dir)
            .unwrap()
            .read()
            .unwrap()
            .group(&gid)
            .unwrap()
            .seats()
            .history(seat)
            .unwrap();
        assert_eq!(
            history
                .iter()
                .map(|entry| (entry.generation, entry.event))
                .collect::<Vec<_>>(),
            vec![(1, SeatHistoryEvent::Join), (2, SeatHistoryEvent::Unbind)],
            "{provider}: {history:?}"
        );
    }

    // A headless seat polling via `--as <seat>` without a bound session is still listening.
    let mut poll = home.command(None);
    poll.args([
        "mail",
        "inbox",
        "--group",
        "trial",
        "--as",
        "stray-unhooked",
        "--wait",
        "0",
        "--json",
    ]);
    let polled = support::SpawnedChild::spawn(&mut poll).wait_within(Duration::from_secs(10));
    assert!(polled.status.success(), "{polled:?}");

    let headless_who = who_row("stray-unhooked");
    assert_eq!(headless_who["held"], true, "{headless_who}");
    assert_eq!(
        headless_who["recipient_state"], "listening",
        "{headless_who}"
    );
    assert!(headless_who["seen"].is_string(), "{headless_who}");

    let headless_send = home.ok(
        COLONEL,
        &[
            "send",
            "stray-unhooked",
            "--id",
            "while-polling",
            "--body",
            "Headless check.",
        ],
    );
    assert_eq!(headless_send["held"], true, "{headless_send}");
    assert_eq!(
        headless_send["recipient_state"], "listening",
        "{headless_send}"
    );
    assert!(
        headless_send["recipient_seen"].is_string(),
        "{headless_send}"
    );

    // Re-joining a vacated seat continues generation numbering from the history.
    let rejoined = ok_as(
        "CODEX_THREAD_ID",
        "sess-stray-claude-2",
        &["mail", "join", "stray-claude", "--group", "trial"],
    );
    assert_eq!(rejoined["generation"], 3);
}

#[test]
fn rebinding_or_unbinding_a_recently_active_seat_resets_seen_and_preserves_same_session() {
    use formation_store::contract::{HookProvider, SeatHistoryEvent};
    use formation_store::{GroupId, HomeStore, SessionId};

    let home = Home::new();
    let home_dir = home.dir();
    let gid = GroupId::try_new("trial").unwrap();
    let run_as = |env_key: &str, session: &str, args: &[&str]| {
        let mut command = home.command(None);
        command
            .env(env_key, session)
            .args(args)
            .env("FORMATION_FORMAT", "json");
        support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10))
    };
    let ok_as = |env_key: &str, session: &str, args: &[&str]| -> Value {
        let out = run_as(env_key, session, args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let who_row = |seat: &str| -> Value {
        home.ok(COLONEL, &["who"])["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == seat)
            .cloned()
            .unwrap()
    };
    let record_claude_prompt = |session: &str| {
        let input = json!({
            "session_id": session,
            "hook_event_name": "UserPromptSubmit",
            "prompt": "Check the build.",
            "cwd": "/project",
        });
        let mut hook = home.command(None);
        hook.env("CLAUDE_CODE_SESSION_ID", session).args([
            "hook",
            "--provider",
            "claude",
            "--event",
            "user-prompt",
        ]);
        let out = support::output_with_input(&mut hook, &home_dir, input.to_string().as_bytes());
        assert!(out.status.success(), "{session}: {out:?}");
    };
    let seat_history = |seat: &str| {
        HomeStore::open(&home_dir)
            .unwrap()
            .read()
            .unwrap()
            .group(&gid)
            .unwrap()
            .seats()
            .history(seat)
            .unwrap()
    };

    // Terminal unbind (`session = None`) and session replacement (`session = Some(new)`).
    for (seat, first_session, replacement, expected_event) in [
        (
            "stray-unbind",
            "sess-unbind-1",
            None,
            SeatHistoryEvent::Unbind,
        ),
        (
            "stray-rebind",
            "sess-rebind-1",
            Some("sess-rebind-2"),
            SeatHistoryEvent::Rebind,
        ),
    ] {
        ok_as(
            "CLAUDE_CODE_SESSION_ID",
            first_session,
            &["mail", "join", seat, "--group", "trial"],
        );
        record_claude_prompt(first_session);

        let before = who_row(seat);
        assert_eq!(before["held"], true, "{seat}: {before}");
        assert_eq!(before["recipient_state"], "working", "{seat}: {before}");
        assert!(before["seen"].is_string(), "{seat}: {before}");

        let rebound = match replacement {
            None => json_of(&home.terminal(None, &["join", seat])),
            Some(next_session) => ok_as(
                "CLAUDE_CODE_SESSION_ID",
                next_session,
                &["mail", "join", seat, "--group", "trial"],
            ),
        };
        assert_eq!(rebound["generation"], 2, "{seat}: {rebound}");
        assert_eq!(rebound["rebound"], true, "{seat}: {rebound}");
        assert_eq!(
            rebound["replaced_session"], first_session,
            "{seat}: {rebound}"
        );

        let after_who = who_row(seat);
        assert_eq!(after_who["held"], false, "{seat}: {after_who}");
        assert_eq!(after_who["recipient_state"], "away", "{seat}: {after_who}");
        assert_eq!(after_who["seen"], Value::Null, "{seat}: {after_who}");

        let msg_id = format!("after-{seat}");
        let after_send = home.ok(
            COLONEL,
            &["send", seat, "--id", &msg_id, "--body", "Anyone home?"],
        );
        assert_eq!(after_send["held"], false, "{seat}: {after_send}");
        assert_eq!(
            after_send["recipient_state"], "away",
            "{seat}: {after_send}"
        );
        assert_eq!(
            after_send["recipient_seen"],
            Value::Null,
            "{seat}: {after_send}"
        );

        let history = seat_history(seat);
        assert_eq!(history.len(), 2, "{seat}: {history:?}");
        assert_eq!(history[0].generation, 1);
        assert_eq!(history[0].event, SeatHistoryEvent::Join);
        assert_eq!(
            history[0].session_id.as_ref().map(SessionId::as_str),
            Some(first_session)
        );
        assert_eq!(history[1].generation, 2);
        assert_eq!(history[1].event, expected_event);
        assert_eq!(
            history[1].session_id.as_ref().map(SessionId::as_str),
            replacement
        );
        assert_eq!(
            history[1]
                .replaced_session_id
                .as_ref()
                .map(SessionId::as_str),
            Some(first_session)
        );
        assert!(history[1].at > 0, "{seat}: {:?}", history[1]);
    }

    // A headless `--as` poll after terminal unbind restores listening presence.
    let mut poll = home.command(None);
    poll.args([
        "mail",
        "inbox",
        "--group",
        "trial",
        "--as",
        "stray-unbind",
        "--wait",
        "0",
        "--json",
    ]);
    let polled = support::SpawnedChild::spawn(&mut poll).wait_within(Duration::from_secs(10));
    assert!(polled.status.success(), "{polled:?}");
    let polled_who = who_row("stray-unbind");
    assert_eq!(polled_who["held"], true, "{polled_who}");
    assert_eq!(polled_who["recipient_state"], "listening", "{polled_who}");
    assert!(polled_who["seen"].is_string(), "{polled_who}");

    // Idempotent same-session re-join preserves generation, hook state, waiter lease and `seen`.
    let same_seat = "stray-same";
    let same_session = "sess-same-1";
    let same_sid = SessionId::try_new(same_session).unwrap();
    ok_as(
        "CLAUDE_CODE_SESSION_ID",
        same_session,
        &["mail", "join", same_seat, "--group", "trial"],
    );
    record_claude_prompt(same_session);
    home.sql(&format!(
        "INSERT INTO group_hook_waiter
            (group_id, seat, token, generation, session_id, pid, heartbeat, expires_at)
         VALUES
            ('trial', '{same_seat}', 1, 1, '{same_session}', 1, unixepoch(), unixepoch() + 60);"
    ));

    let before_same = who_row(same_seat);
    let before_state = HomeStore::open(&home_dir)
        .unwrap()
        .read()
        .unwrap()
        .group(&gid)
        .unwrap()
        .seats()
        .get(same_seat)
        .unwrap()
        .unwrap();
    assert_eq!(before_state.generation, 1);
    assert_eq!(before_state.hook_provider, Some(HookProvider::Claude));
    assert_eq!(before_state.hook_busy, Some(true));
    assert!(before_state.seen > 0);
    assert_eq!(before_same["held"], true, "{before_same}");
    assert_eq!(before_same["recipient_state"], "listening", "{before_same}");

    let rejoined = ok_as(
        "CLAUDE_CODE_SESSION_ID",
        same_session,
        &["mail", "join", same_seat, "--group", "trial"],
    );
    assert_eq!(rejoined["generation"], 1, "{rejoined}");
    assert_eq!(rejoined["rebound"], false, "{rejoined}");
    assert_eq!(rejoined["replaced_session"], Value::Null, "{rejoined}");

    let after_same = who_row(same_seat);
    assert_eq!(after_same["held"], before_same["held"], "{after_same}");
    assert_eq!(
        after_same["recipient_state"], before_same["recipient_state"],
        "{after_same}"
    );
    assert_eq!(after_same["seen"], before_same["seen"], "{after_same}");

    let store = HomeStore::open(&home_dir).unwrap();
    let reader = store.read().unwrap();
    let group = reader.group(&gid).unwrap();
    let after_state = group.seats().get(same_seat).unwrap().unwrap();
    assert_eq!(after_state.generation, before_state.generation);
    assert_eq!(after_state.session_id.as_ref(), Some(&same_sid));
    assert_eq!(after_state.hook_provider, before_state.hook_provider);
    assert_eq!(after_state.hook_busy, before_state.hook_busy);
    assert_eq!(after_state.seen, before_state.seen);
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap();
    assert!(
        group
            .hook_waiter()
            .holds_lease_for_generation(same_seat, 1, 1, &same_sid, now)
            .unwrap()
    );
    let history = group.seats().history(same_seat).unwrap();
    assert_eq!(history.len(), 1, "{history:?}");
    assert_eq!(history[0].event, SeatHistoryEvent::Join);
}
