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
    assert!(
        message.contains("pass ROOM or --room NAME|PATH"),
        "{message}"
    );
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
fn positional_rooms_select_only_the_invocation() {
    let home = Home::new();
    home.apply_roster("trial");
    assert!(
        home.piped(Some("second-chief"), &["join", "chief", "second"])
            .status
            .success()
    );
    home.apply_roster("second");
    let prefixed = home.piped(Some("prefixed"), &["join", "g-21", "--room", "second"]);
    assert!(prefixed.status.success(), "{prefixed:?}");
    let who = home.piped(Some("prefixed"), &["who", "second", "--json"]);
    assert!(String::from_utf8(who.stdout).unwrap().contains("g-21"));
    let sent = home.send_to_admiral("second-chief", "second", "second-msg", "Second room.");
    assert!(
        home.piped(Some("second-captain"), &["join", "captain", "second"])
            .status
            .success()
    );
    let send = home.piped(
        Some("second-chief"),
        &[
            "send", "captain", "--id", "direct", "second", "--body", "hello",
        ],
    );
    assert!(send.status.success(), "{send:?}");
    let inbox = home.piped(Some("second-captain"), &["inbox", "second", "--json"]);
    let messages: serde_json::Value = serde_json::from_slice(&inbox.stdout).unwrap();
    assert_eq!(messages["messages"][0]["body"], "hello");
    let mut watch_command = home.command(Some("second-chief"));
    watch_command.args([
        "watch", "add", "ci", "second", "--", "printf", "--room", "--room",
    ]);
    let watch = support::SpawnedChild::spawn(&mut watch_command)
        .wait_within(std::time::Duration::from_secs(10));
    assert!(watch.status.success(), "{watch:?}");
    let list = home.terminal_cmd(None, &["watch", "list", "second", "--json"]);
    assert!(list.stdout.contains("--room"), "{}", list.stdout);

    for command in [
        vec!["mail", "inbox"],
        vec!["status"],
        vec!["request", "list"],
        vec!["watch", "list"],
    ] {
        let mut positional = command.clone();
        positional.extend(["second", "--json"]);
        let mut option = command;
        option.extend(["--room", "second", "--json"]);
        let selected = home.terminal_cmd(None, &positional);
        let flagged = home.terminal_cmd(None, &option);
        assert_eq!(json_of(&selected), json_of(&flagged), "{positional:?}");
    }
    let receipt = sent["receipt"].as_i64().unwrap().to_string();
    let shown = home.terminal_cmd(None, &["mail", "show", &receipt, "second", "--json"]);
    assert!(shown.status.success(), "{}", shown.stderr);
    let path = home
        .database()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("second");
    let path = path.to_str().unwrap();
    let by_path = home.terminal_cmd(None, &["mail", "inbox", path, "--json"]);
    assert_eq!(json_of(&by_path)["messages"][0]["body"], "Second room.");
    let unknown = home.terminal_cmd(None, &["mail", "inbox", "missing", "--json"]);
    terminal_refused(&unknown, "room_not_found");
    let cross_room = home.piped(Some(CAPTAIN), &["inbox", "second"]);
    refused(&cross_room, "seat_required");
    let bound = home.piped(Some(CAPTAIN), &["inbox", "--json"]);
    assert!(bound.status.success(), "{bound:?}");

    let before = home.snapshot();
    for (args, expected) in [
        (
            vec![
                "mail",
                "--room",
                "second",
                "send",
                "chief",
                "--room=trial",
                "--id",
                "duplicate",
                "--body",
                "x",
            ],
            Some("--room cannot be used multiple times"),
        ),
        (
            vec![
                "mail",
                "--room",
                "second",
                "send",
                "chief",
                "second",
                "--id",
                "duplicate",
                "--body",
                "x",
            ],
            Some("ROOM cannot be used with --room"),
        ),
        (
            vec![
                "mail",
                "send",
                "chief",
                "second",
                "--room",
                "second",
                "--id",
                "duplicate",
                "--body",
                "x",
            ],
            None,
        ),
        (vec!["roster", "apply", "second", "--room", "second"], None),
        (vec!["roster", "show", "second", "--room", "second"], None),
    ] {
        let mut command = home.command(Some(CHIEF));
        command.env("FORMATION_FORMAT", "human").args(&args);
        let out = support::SpawnedChild::spawn(&mut command)
            .wait_within(std::time::Duration::from_secs(10));
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        if let Some(expected) = expected {
            let stderr = String::from_utf8(out.stderr).unwrap();
            assert!(stderr.contains(expected), "{args:?}: {stderr:?}");
            assert!(stderr.ends_with('\n'), "{args:?}: {stderr:?}");
        }
    }
    for (format, json_flag) in [
        ("auto", true),
        ("json", false),
        ("auto", false),
        ("human", true),
    ] {
        let mut command = home.command(Some(CHIEF));
        command.env("FORMATION_FORMAT", format).args([
            "mail",
            "--room",
            "second",
            "send",
            "chief",
            "second",
            "--id",
            "duplicate",
            "--body",
            "x",
        ]);
        if json_flag {
            command.arg("--json");
        }
        let out = support::SpawnedChild::spawn(&mut command)
            .wait_within(std::time::Duration::from_secs(10));
        assert_eq!(out.status.code(), Some(2), "{format}: {out:?}");
        assert!(out.stdout.is_empty(), "{format}: {out:?}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "room_selector_conflict");
        assert_eq!(
            error["error"],
            "ROOM cannot be used with --room; choose one room selector"
        );
        assert!(out.stderr.ends_with(b"\n"));
    }
    let mut command = home.command(Some(CHIEF));
    command.args([
        "mail",
        "--room",
        "second",
        "send",
        "chief",
        "--room=trial",
        "--json",
        "--id",
        "duplicate",
        "--body",
        "x",
    ]);
    let out =
        support::SpawnedChild::spawn(&mut command).wait_within(std::time::Duration::from_secs(10));
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("--room cannot be used multiple times")
    );
    home.assert_unchanged(&before);
}

#[test]
fn roster_room_selection_requires_explicit_apply_and_checks_before_stdin() {
    use std::time::Duration;

    let home = Home::new();
    home.apply_roster("trial");
    let before = home.snapshot();
    for args in [
        vec!["roster", "apply"],
        vec!["roster", "apply", "trial", "--room", "trial"],
        vec!["roster", "show", "trial", "--room", "trial"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        let mut command = home.command(Some(CHIEF));
        command.env("FORMATION_ROOM", "trial").args(&args);
        let out = support::SpawnedChild::spawn_with_stdin(&mut command, Stdio::from(reader))
            .wait_within(Duration::from_secs(10));
        drop(writer);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
    home.assert_unchanged(&before);
    let implicit = home.terminal_cmd(Some(CHIEF), &["roster", "show", "--json"]);
    let positional = home.terminal_cmd(Some(CHIEF), &["roster", "show", "trial", "--json"]);
    let flag = home.terminal_cmd(
        Some(CHIEF),
        &["roster", "show", "--room", "trial", "--json"],
    );
    assert_eq!(json_of(&implicit), json_of(&positional));
    assert_eq!(json_of(&flag), json_of(&positional));
    let roster = json!({"version": 2, "seats": [
        {"name": "chief", "role": "chief", "host": "claude-desktop"}
    ], "routes": []});
    for args in [
        vec!["roster", "apply", "trial"],
        vec!["roster", "apply", "--room", "trial"],
    ] {
        let mut command = home.command(Some(CHIEF));
        command.args(&args);
        let out = support::output_with_input(
            &mut command,
            home.database().parent().unwrap(),
            &serde_json::to_vec(&roster).unwrap(),
        );
        assert!(out.status.success(), "{args:?}: {out:?}");
    }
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
    // The reader holds its lease before its first pass records `last_read`; wait for both, so
    // the snapshot each refusal is compared against is not overtaken by that first pass.
    reader.until(Duration::from_secs(10), || {
        let list = seat(&["list"]);
        (list["reader"]["active"].is_object() && !list["watches"][0]["last_read"].is_null())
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
        assert!(out.stderr.contains("pass ROOM or --room"), "{}", out.stderr);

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
