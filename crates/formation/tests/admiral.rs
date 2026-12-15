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
