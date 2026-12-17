//! Admiral integration tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use serde_json::json;
use std::io::Write;
use std::process::Stdio;

use support::admiral::{
    CAPTAIN, CHIEF, Home, admiral_row, code, empty_admiral, json_of, refused, terminal_refused,
};

#[test]
fn terminal_close_audits_writes_and_preserves_closed_lookups() {
    for handoff_command in ["roster", "procedure"] {
        let home = Home::new();
        home.apply_roster("trial");
        let catalog = json!({"version": 3,
            "procedure_steps": [{"id": "handoff", "instructions": "Record work.",
                "evidence": "self_report"}],
            "procedures": [{"role": "captain", "phase": "close", "scope": "seat",
                "steps": ["handoff"]}]});
        let mut command = home.command(Some(CHIEF));
        command.args(["house", "load", "--room", "trial"]);
        let loaded = support::output_with_input(
            &mut command,
            home.database().parent().unwrap(),
            &serde_json::to_vec(&catalog).unwrap(),
        );
        assert!(loaded.status.success(), "{loaded:?}");

        let failed = home.terminal_cmd(None, &["roster", "close", "--room", "trial", "--json"]);
        terminal_refused(&failed, "closing_duties_pending");
        let event = home.audit().pop().unwrap();
        assert_eq!(event["command"], "roster close");
        assert_eq!(event["caller"], "admiral");
        assert_eq!(event["terminal"], true);
        assert_eq!(event["status"], "failure");
        assert_eq!(event["error_code"], "closing_duties_pending");

        let verb = if handoff_command == "roster" {
            "close"
        } else {
            "handoff"
        };
        let args = [
            handoff_command,
            verb,
            "--room",
            "trial",
            "--json",
            "--handoff-owner",
            "next",
            "--handoff-reason",
            "outage",
            "--unresolved",
            "captain/handoff",
            "--next-action",
            "finish work",
        ];
        let closed = home.terminal_cmd(None, &args);
        assert_eq!(json_of(&closed)["outcome"], "incomplete");
        let event = home.audit().pop().unwrap();
        assert_eq!(event["command"], "roster close");
        assert_eq!(event["caller"], "admiral");
        assert_eq!(event["terminal"], true);
        assert_eq!(event["status"], "success");
        json_of(&home.terminal_cmd(None, &args));
        json_of(&home.terminal_cmd(None, &["roster", "close", "--room", "trial", "--json"]));
        let before = home.snapshot();
        json_of(&home.terminal_cmd(None, &args));
        json_of(&home.terminal_cmd(None, &["roster", "close", "--room", "trial", "--json"]));
        home.assert_unchanged(&before);
    }

    let home = Home::new();
    home.apply_roster("trial");
    let catalog = json!({"version": 3,
        "procedure_steps": [{"id": "handoff", "instructions": "Record work.",
            "evidence": "self_report"}],
        "procedures": [{"role": "captain", "phase": "close", "scope": "seat",
            "steps": ["handoff"]}]});
    let mut command = home.command(Some(CHIEF));
    command.args(["house", "load", "--room", "trial"]);
    let loaded = support::output_with_input(
        &mut command,
        home.database().parent().unwrap(),
        &serde_json::to_vec(&catalog).unwrap(),
    );
    assert!(loaded.status.success(), "{loaded:?}");
    let mut watch = home.command(Some(CHIEF));
    watch.args([
        "watch", "add", "ci", "--room", "trial", "--every", "10", "--", "true",
    ]);
    let added = support::output_with_input(&mut watch, home.database().parent().unwrap(), b"");
    assert!(added.status.success(), "{added:?}");

    let audit_count = home.audit().len();
    let failed = home.terminal_cmd(None, &["roster", "close", "--room", "trial", "--json"]);
    terminal_refused(&failed, "watches_active");
    let events = home.audit();
    assert_eq!(events.len(), audit_count + 1, "{events:?}");
    let event = events.last().unwrap();
    assert_eq!(event["command"], "roster close");
    assert_eq!(event["caller"], "admiral");
    assert_eq!(event["terminal"], true);
    assert_eq!(event["status"], "failure");
    assert_eq!(event["error_code"], "watches_active");

    let home = Home::new();
    home.close_room("trial");
    let event = home.audit().pop().unwrap();
    assert_eq!(
        (
            event["command"].as_str(),
            event["caller"].as_str(),
            event["status"].as_str()
        ),
        (Some("roster close"), Some("admiral"), Some("success"))
    );
    assert_eq!(event["terminal"], true);
}

#[test]
fn a_terminal_call_with_no_session_is_the_admiral_and_the_audit_says_so() {
    let home = Home::new();
    let inbox = json_of(&home.terminal(None, &["inbox"]));
    assert_eq!(inbox, json!({"messages": []}));
    let last = home.audit().pop().unwrap();
    assert_eq!(last["command"], "mail inbox");
    assert_eq!(last["status"], "success");
    assert_eq!(last["caller"], "admiral");
    assert_eq!(last["terminal"], true);
    assert_eq!(
        last["inputs"],
        json!({"wait": {"duration": {"secs": 0, "nanos": 0}}})
    );

    // Outside an agent session, `--as admiral` is the same as leaving `--as` out.
    json_of(&home.terminal(None, &["--as", "admiral", "inbox"]));
    let last = home.audit().pop().unwrap();
    assert_eq!(
        (&last["command"], &last["caller"]),
        (&json!("mail inbox"), &json!("admiral"))
    );

    let row = admiral_row(&json_of(&home.terminal(None, &["who"])));
    assert_eq!(row, empty_admiral());
    assert_eq!(home.audit().pop().unwrap()["inputs"], json!({}));
}

#[test]
fn the_admiral_inbox_defaults_to_the_only_active_room() {
    let home = Home::new();
    home.apply_roster("trial");
    let sent = home.send_to_admiral(CHIEF, "trial", "default-1", "Read this room.");

    let closed = home.piped(
        Some("old-room-chief"),
        &["join", "chief", "--room", "closed"],
    );
    assert!(closed.status.success(), "{closed:?}");
    home.close_room("closed");

    let inbox = json_of(&home.terminal_default(None, &["inbox"]));
    assert_eq!(inbox["messages"][0]["receipt"], sent["receipt"]);
    assert_eq!(inbox["messages"][0]["body"], "Read this room.");
}

#[test]
fn ambiguous_and_missing_active_rooms_are_named_in_room_required_refusals() {
    let home = Home::new();
    let joined = home.piped(
        Some("second-room-chief"),
        &["join", "chief", "--room", "second"],
    );
    assert!(joined.status.success(), "{joined:?}");

    let before = home.snapshot();
    let ambiguous = home.terminal_default(None, &["inbox"]);
    terminal_refused(&ambiguous, "room_required");
    let message = &ambiguous.stderr;
    assert!(message.contains("multiple rooms are active"), "{message}");
    assert!(message.contains("trial"), "{message}");
    assert!(message.contains("second"), "{message}");
    home.assert_unchanged(&before);

    home.close_room("trial");
    home.close_room("second");
    let none = home.terminal_default(None, &["inbox"]);
    terminal_refused(&none, "room_required");
    let message = &none.stderr;
    assert!(message.contains("no room is active"), "{message}");
}

#[test]
fn explicit_room_options_precede_the_default_and_named_seats_still_need_a_room() {
    let home = Home::new();
    home.apply_roster("trial");
    let trial = home.send_to_admiral(CHIEF, "trial", "trial-1", "From trial.");

    let joined = home.piped(
        Some("second-room-chief"),
        &["join", "chief", "--room", "second"],
    );
    assert!(joined.status.success(), "{joined:?}");
    home.apply_roster("second");
    let second = home.send_to_admiral("second-room-chief", "second", "second-1", "From second.");

    let from_environment =
        json_of(&home.terminal_default_with_room_env(None, "second", &["inbox"]));
    assert_eq!(
        from_environment["messages"][0]["receipt"],
        second["receipt"]
    );

    let from_option = json_of(&home.terminal_default_with_room_env(
        None,
        "second",
        &["--room", "trial", "inbox"],
    ));
    assert_eq!(from_option["messages"][0]["receipt"], trial["receipt"]);

    let named = home.terminal_default(None, &["--as", "chief", "inbox"]);
    terminal_refused(&named, "room_required");
    assert!(named.stderr.contains("pass --room"));
}

#[test]
fn a_script_or_an_unjoined_session_still_needs_a_seat_and_an_explicit_seat_is_unchanged() {
    let home = Home::new();
    refused(
        &home.piped(None, &["--room", "trial", "inbox"]),
        "seat_required",
    );
    refused(
        &home.piped(
            None,
            &[
                "--room", "trial", "send", "captain", "--id", "x", "--body", "hi",
            ],
        ),
        "seat_required",
    );
    terminal_refused(
        &home.terminal(Some("stranger"), &["inbox"]),
        "seat_required",
    );

    let before = home.audit().len();
    home.ok(
        CAPTAIN,
        &["send", "chief", "--id", "c-1", "--body", "Report."],
    );
    let chief = json_of(&home.terminal(None, &["--as", "chief", "inbox"]));
    assert_eq!(chief["messages"][0]["sender"], "captain");
    assert!(chief["messages"][0].get("terminal").is_none());
    let events = home.audit();
    assert_eq!(
        events.len(),
        before + 1,
        "only the send is audited: {events:?}"
    );
    assert!(events.iter().all(|event| event.get("caller").is_none()));
}

#[test]
fn no_join_session_or_roster_takes_the_admiral_name() {
    let home = Home::new();
    refused(
        &home.piped(None, &["join", "admiral", "--room", "trial"]),
        "reserved_seat",
    );
    refused(
        &home.piped(Some("fresh"), &["join", "admiral", "--room", "trial"]),
        "reserved_seat",
    );
    terminal_refused(
        &home.terminal(Some(CHIEF), &["--as", "admiral", "inbox"]),
        "reserved_seat",
    );
    refused(
        &home.piped(Some(CHIEF), &["--room", "trial", "--as", "admiral", "who"]),
        "reserved_seat",
    );

    let mut check = home
        .command(None)
        .args(["roster", "check", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let roster = json!({
        "version": 2,
        "seats": [{"name": "admiral", "role": "chief", "host": "claude-desktop"}],
        "routes": []
    });
    check
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&roster).unwrap())
        .unwrap();
    let out = check.wait_with_output().unwrap();
    assert_eq!(code(&out.stderr), "reserved_seat", "{out:?}");
}

#[test]
fn admiral_watch_verbs_observe_the_seat_boundary() {
    use std::time::Duration;

    let home = Home::new();
    let seat = |args: &[&str]| {
        let mut command = home.command(Some(CHIEF));
        command
            .args(["watch", "--room", "trial"])
            .arg(args[0])
            .args(if args[0] == "list" {
                vec!["--json"]
            } else {
                vec![]
            })
            .args(&args[1..]);
        let out = support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10));
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice::<serde_json::Value>(&out.stdout)
            .unwrap_or_else(|error| panic!("{args:?}: {out:?}: {error}"))
    };
    seat(&["add", "ci", "--", "true"]);
    let marker = home.database().parent().unwrap().join("probe-ran");
    let probe = format!("touch {}", marker.display());
    let wait_probe = format!("ci={probe}");
    let mut reader_cmd = home.command(Some(CHIEF));
    reader_cmd.args(["watch", "--room", "trial", "run"]);
    let mut reader = support::SpawnedChild::spawn(&mut reader_cmd);
    reader.until(Duration::from_secs(10), || {
        seat(&["list"])["reader"]["active"]
            .is_object()
            .then_some(())
    });
    let before = seat(&["list"]);
    let cases: &[(&[&str], bool)] = &[
        (&["add", "other", "--", &probe], false),
        (&["pause", "ci", "--to", "chief"], false),
        (&["resume", "ci", "--to", "chief"], false),
        (&["run"], false),
        (&["wait", "--probe", &wait_probe, "--timeout", "0"], false),
        (&["remove", "ci"], false),
        (&["list"], true),
        (&["check", "--", "printf 'id\\titem\\n'"], true),
        (&["stop"], true),
        (&["remove", "ci", "--to", "chief"], true),
    ];
    for &(args, allowed) in cases {
        let mut full = vec!["watch", "--room", "trial"];
        full.push(args[0]);
        if args[0] == "list" {
            full.push("--json");
        }
        full.extend_from_slice(&args[1..]);
        let mut command = home.command(None);
        command.env("FORMATION_FORMAT", "json").args(&full);
        let out = support::on_terminal(command);
        if allowed {
            assert!(out.status.success(), "{}", out.stderr);
            match args[0] {
                "list" => assert_eq!(json_of(&out), seat(&["list"])),
                "check" => assert_eq!(json_of(&out), seat(args)),
                "stop" => assert!(seat(&["list"])["reader"]["state"] == "stopped"),
                "remove" => assert!(seat(&["list"])["watches"].as_array().unwrap().is_empty()),
                _ => unreachable!(),
            }
        } else {
            terminal_refused(&out, "seat_required");
            let after = seat(&["list"]);
            assert_eq!(after["watches"], before["watches"]);
            assert_eq!(
                after["reader"]["active"]["pid"],
                before["reader"]["active"]["pid"]
            );
            assert!(!marker.exists());
        }
    }
    assert!(reader.wait_within(Duration::from_secs(5)).status.success());
    let audit = home.audit();
    for action in ["watch stop", "watch remove"] {
        assert!(audit.iter().any(|event| event["command"] == action
            && event["caller"] == "admiral"
            && event["status"] == "success"));
    }
}

#[test]
fn admiral_watch_run_and_wait_resolve_the_default_room() {
    use std::time::Duration;

    let home = Home::new();
    let terminal_watch = |args: &[&str]| {
        let mut command = home.command(None);
        command
            .env("FORMATION_FORMAT", "json")
            .arg("watch")
            .args(args);
        support::on_terminal(command)
    };
    let piped_watch = |args: &[&str]| {
        let mut command = home.command(None);
        command
            .env("FORMATION_FORMAT", "json")
            .arg("watch")
            .args(args);
        support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10))
    };
    let run: &[&str] = &["run"];
    let wait: &[&str] = &["wait", "--probe", "ci=true", "--timeout", "0"];

    // One active room: the terminal admiral resolves the default room, then
    // meets the seat boundary like `watch add`.
    terminal_refused(&terminal_watch(run), "seat_required");
    terminal_refused(
        &terminal_watch(&["--as", "admiral", "run"]),
        "seat_required",
    );
    terminal_refused(&terminal_watch(wait), "seat_required");
    terminal_refused(
        &terminal_watch(&[
            "--as",
            "admiral",
            "wait",
            "--probe",
            "ci=true",
            "--timeout",
            "0",
        ]),
        "seat_required",
    );

    // Without a terminal there is no admiral, so the room itself is required.
    for args in [run, wait] {
        let out = piped_watch(args);
        refused(&out, "room_required");
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(message.contains("pass --room"), "{message}");
    }

    // An explicit room keeps the seat boundary off-terminal too.
    for args in [run, wait] {
        let mut full = vec!["--room", "trial"];
        full.extend_from_slice(args);
        refused(&piped_watch(&full), "seat_required");
    }

    // Several active rooms: the terminal admiral names them instead of
    // asking for `--room`.
    let joined = home.piped(
        Some("second-room-chief"),
        &["join", "chief", "--room", "second"],
    );
    assert!(joined.status.success(), "{joined:?}");
    for args in [run, wait] {
        let out = terminal_watch(args);
        terminal_refused(&out, "room_required");
        assert!(
            out.stderr.contains("multiple rooms are active"),
            "{}",
            out.stderr
        );
        assert!(out.stderr.contains("trial"), "{}", out.stderr);
        assert!(out.stderr.contains("second"), "{}", out.stderr);
        assert!(!out.stderr.contains("pass --room"), "{}", out.stderr);

        let out = piped_watch(args);
        refused(&out, "room_required");
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(message.contains("pass --room"), "{message}");
    }

    // No active room: the terminal admiral says so instead of asking for `--room`.
    home.close_room("trial");
    home.close_room("second");
    for args in [run, wait] {
        let out = terminal_watch(args);
        terminal_refused(&out, "room_required");
        assert!(out.stderr.contains("no room is active"), "{}", out.stderr);
        assert!(!out.stderr.contains("pass --room"), "{}", out.stderr);
    }
}
