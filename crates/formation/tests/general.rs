//! The general's terminal: default group, seat boundary and selectors.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[path = "support/legacy_room.rs"]
mod legacy_room;
#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use serde_json::json;
use std::process::Stdio;

use support::general::{
    COLONEL, Home, LIEUTENANT, empty_general, general_row, json_of, refused,
    terminal_readable_refused, terminal_refused,
};
use support::staffed;

#[test]
fn a_terminal_call_with_no_session_is_the_general_and_the_audit_says_so() {
    let home = Home::new();
    let inbox = json_of(&home.terminal(None, &["inbox"]));
    assert_eq!(inbox, json!({"messages": []}));
    let last = home.audit().pop().unwrap();
    assert_eq!(last["command"], "mail inbox");
    assert_eq!(last["status"], "success");
    assert_eq!(last["caller"], "general");
    assert_eq!(last["terminal"], true);
    assert_eq!(
        last["inputs"],
        json!({"wait": {"duration": {"secs": 0, "nanos": 0}}})
    );

    // Outside an agent session, `--as general` is the same as leaving `--as` out.
    json_of(&home.terminal(None, &["--as", "general", "inbox"]));
    let last = home.audit().pop().unwrap();
    assert_eq!(
        (&last["command"], &last["caller"]),
        (&json!("mail inbox"), &json!("general"))
    );

    let row = general_row(&json_of(&home.terminal(None, &["who"])));
    assert_eq!(row, empty_general());
    assert_eq!(home.audit().pop().unwrap()["inputs"], json!({}));
}

#[test]
fn the_general_inbox_defaults_to_the_only_active_group() {
    let home = Home::new();
    home.apply_roster("trial");
    let sent = home.send_to_general(COLONEL, "trial", "default-1", "Read this group.");

    staffed::join(&home.dir(), "closed", "colonel", Some("old-group-colonel"));
    home.close_group("closed");

    let inbox = json_of(&home.terminal_default(None, &["inbox"]));
    assert_eq!(inbox["messages"][0]["receipt"], sent["receipt"]);
    assert_eq!(inbox["messages"][0]["body"], "Read this group.");
}

#[test]
fn ambiguous_and_missing_active_groups_are_named_in_group_required_refusals() {
    let home = Home::new();
    staffed::join(
        &home.dir(),
        "second",
        "colonel",
        Some("second-group-colonel"),
    );

    let before = home.snapshot();
    let ambiguous = home.terminal_default(None, &["inbox"]);
    terminal_refused(&ambiguous, "room_required");
    let message = &ambiguous.stderr;
    assert!(
        message.contains("multiple groups are not closed"),
        "{message}"
    );
    assert!(message.contains("pass --group"), "{message}");
    assert!(message.contains("trial"), "{message}");
    assert!(message.contains("second"), "{message}");
    home.assert_unchanged(&before);

    home.close_group("trial");
    home.close_group("second");
    let none = home.terminal_default(None, &["inbox"]);
    terminal_refused(&none, "room_required");
    let message = &none.stderr;
    assert!(message.contains("no group is active"), "{message}");
}

#[test]
fn unnamed_group_show_and_status_pick_the_same_current_group_beside_legacy_rooms() {
    let home = Home::new();
    let rooms = home.dir().join("rooms");
    drop(legacy_room::create(&rooms.join("old-open"), true));
    std::fs::create_dir_all(rooms.join("old-broken")).unwrap();
    std::fs::write(rooms.join("old-broken/inbox.sqlite3"), "not a database").unwrap();

    let status = json_of(&home.terminal_cmd(None, &["status", "--json"]));
    assert_eq!(status["group"], "trial", "{status}");
    let shown = json_of(&home.terminal_cmd(None, &["group", "show", "--json"]));
    assert_eq!(shown["id"], "trial", "{shown}");

    let named = json_of(&home.terminal_cmd(None, &["group", "show", "old-open", "--json"]));
    assert_eq!(
        (&named["id"], &named["source"]),
        (&json!("old-open"), &json!("legacy_room"))
    );

    // Two current groups are ambiguous, and one of none is never a legacy room.
    staffed::join(&home.dir(), "second", "colonel", Some("second-colonel"));
    for args in [
        ["status", "--json"].as_slice(),
        &["group", "show", "--json"],
    ] {
        let out = home.terminal_cmd(None, args);
        terminal_refused(&out, "room_required");
        assert!(
            out.stderr
                .contains("multiple groups are not closed: second, trial; pass --group"),
            "{args:?}: {}",
            out.stderr
        );
    }
    home.close_group("trial");
    home.close_group("second");
    for args in [
        ["status", "--json"].as_slice(),
        &["group", "show", "--json"],
    ] {
        let out = home.terminal_cmd(None, args);
        terminal_refused(&out, "room_required");
        assert!(
            out.stderr.contains("no group is active"),
            "{args:?}: {}",
            out.stderr
        );
    }
}

#[test]
fn a_terminal_join_defaults_to_the_sole_active_group_and_names_the_selector_when_none_is_active() {
    let home = Home::new();
    home.apply_roster("trial");

    // Exactly one active group: a terminal join with no selector joins it.
    let joined = home.terminal_cmd(None, &["mail", "join", "worker", "--json"]);
    assert_eq!(json_of(&joined)["seat"], "worker", "{}", joined.stdout);
    let who = json_of(&home.terminal_default(None, &["who"]));
    assert!(who.to_string().contains("worker"), "{who}");

    // No active group: the refusal says how to open one.
    home.close_group("trial");
    let none = home.terminal_cmd(None, &["mail", "join", "worker"]);
    terminal_readable_refused(
        &none,
        "group required: no group is active; open one with `formation group add`",
    );
}

#[test]
fn explicit_group_options_precede_the_default_and_named_seats_still_need_a_group() {
    let home = Home::new();
    home.apply_roster("trial");
    let trial = home.send_to_general(COLONEL, "trial", "trial-1", "From trial.");

    staffed::join(
        &home.dir(),
        "second",
        "colonel",
        Some("second-group-colonel"),
    );
    home.apply_roster("second");
    let second = home.send_to_general("second-group-colonel", "second", "second-1", "From second.");

    let from_environment =
        json_of(&home.terminal_default_with_group_env(None, "second", &["inbox"]));
    assert_eq!(
        from_environment["messages"][0]["receipt"],
        second["receipt"]
    );

    let from_option = json_of(&home.terminal_default_with_group_env(
        None,
        "second",
        &["--group", "trial", "inbox"],
    ));
    assert_eq!(from_option["messages"][0]["receipt"], trial["receipt"]);

    let named = home.terminal_default(None, &["--as", "colonel", "inbox"]);
    terminal_refused(&named, "room_required");
    assert!(named.stderr.contains("pass --group"));
}

#[test]
fn a_script_or_an_unjoined_session_still_needs_a_seat_and_an_explicit_seat_is_unchanged() {
    let home = Home::new();
    refused(
        &home.piped(None, &["--group", "trial", "inbox"]),
        "seat_required",
    );
    refused(
        &home.piped(
            None,
            &[
                "--group",
                "trial",
                "send",
                "lieutenant",
                "--id",
                "x",
                "--body",
                "hi",
            ],
        ),
        "seat_required",
    );
    terminal_refused(
        &home.terminal(Some("stranger"), &["inbox"]),
        "unauthorized_session",
    );

    let before = home.audit().len();
    home.ok(
        LIEUTENANT,
        &["send", "colonel", "--id", "c-1", "--body", "Report."],
    );
    let colonel = json_of(&home.terminal(None, &["--as", "colonel", "inbox"]));
    assert_eq!(colonel["messages"][0]["sender"], "lieutenant");
    assert!(colonel["messages"][0].get("terminal").is_none());
    let events = home.audit();
    assert_eq!(
        events.len(),
        before + 1,
        "only the send is audited: {events:?}"
    );
    assert!(events.iter().all(|event| event.get("caller").is_none()));
}

#[test]
fn no_join_or_session_takes_the_general_name() {
    let home = Home::new();
    refused(
        &home.piped(None, &["join", "general", "--group", "trial"]),
        "reserved_seat",
    );
    refused(
        &home.piped(Some("fresh"), &["join", "general", "--group", "trial"]),
        "reserved_seat",
    );
    terminal_refused(
        &home.terminal(Some(COLONEL), &["--as", "general", "inbox"]),
        "reserved_seat",
    );
    refused(
        &home.piped(
            Some(COLONEL),
            &["--group", "trial", "--as", "general", "who"],
        ),
        "reserved_seat",
    );
}

#[test]
fn general_watch_verbs_observe_the_seat_boundary() {
    use std::time::Duration;

    let home = Home::new();
    let seat = |args: &[&str]| {
        let mut command = home.command(Some(COLONEL));
        command
            .args(["watch", "--group", "trial"])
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
    let mut reader_cmd = home.command(Some(COLONEL));
    reader_cmd.args(["watch", "--group", "trial", "run"]);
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
        (&["pause", "ci", "--to", "colonel"], false),
        (&["resume", "ci", "--to", "colonel"], false),
        (&["run"], false),
        (&["wait", "--probe", &wait_probe, "--timeout", "0"], false),
        (&["remove", "ci"], false),
        (&["list"], true),
        (&["check", "--", "printf 'id\\titem\\n'"], true),
        (&["stop"], true),
        (&["remove", "ci", "--to", "colonel"], true),
    ];
    for &(args, allowed) in cases {
        let mut full = vec!["watch", "--group", "trial"];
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
            && event["caller"] == "general"
            && event["status"] == "success"));
    }
}

#[test]
fn general_watch_run_and_wait_resolve_the_default_group() {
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

    // One active group: the terminal general resolves the default group, then
    // meets the seat boundary like `watch add`.
    terminal_refused(&terminal_watch(run), "seat_required");
    terminal_refused(
        &terminal_watch(&["--as", "general", "run"]),
        "seat_required",
    );
    terminal_refused(&terminal_watch(wait), "seat_required");
    terminal_refused(
        &terminal_watch(&[
            "--as",
            "general",
            "wait",
            "--probe",
            "ci=true",
            "--timeout",
            "0",
        ]),
        "seat_required",
    );

    // Without a terminal there is no general, so the group itself is required.
    for args in [run, wait] {
        let out = piped_watch(args);
        refused(&out, "room_required");
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(message.contains("pass --group"), "{message}");
    }

    // An explicit group keeps the seat boundary off-terminal too.
    for args in [run, wait] {
        let mut full = vec!["--group", "trial"];
        full.extend_from_slice(args);
        refused(&piped_watch(&full), "seat_required");
    }

    // Several active groups: the terminal general names them instead of
    // asking for `--group`.
    staffed::join(
        &home.dir(),
        "second",
        "colonel",
        Some("second-group-colonel"),
    );
    for args in [run, wait] {
        let out = terminal_watch(args);
        terminal_refused(&out, "room_required");
        assert!(
            out.stderr.contains("multiple groups are not closed"),
            "{}",
            out.stderr
        );
        assert!(out.stderr.contains("trial"), "{}", out.stderr);
        assert!(out.stderr.contains("second"), "{}", out.stderr);
        assert!(out.stderr.contains("pass --group"), "{}", out.stderr);

        let out = piped_watch(args);
        refused(&out, "room_required");
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(message.contains("pass --group"), "{message}");
    }

    // No active group: the terminal general says so instead of asking for `--group`.
    home.close_group("trial");
    home.close_group("second");
    for args in [run, wait] {
        let out = terminal_watch(args);
        terminal_refused(&out, "room_required");
        assert!(out.stderr.contains("no group is active"), "{}", out.stderr);
        assert!(!out.stderr.contains("pass --group"), "{}", out.stderr);
    }
}

#[test]
fn group_flags_work_in_both_positions_and_with_joined_sessions() {
    use std::time::Duration;

    let home = Home::new();
    home.apply_roster("trial");
    staffed::join(&home.dir(), "second", "colonel", Some("second-colonel"));
    home.apply_roster("second");
    let trial_msg = home.send_to_general(COLONEL, "trial", "t-1", "Trial note.");
    let second_msg = home.send_to_general("second-colonel", "second", "s-1", "Second note.");

    let before_status = home.snapshot();

    // `--group` works before and after the command.
    let expected_status =
        json_of(&home.terminal_cmd(None, &["status", "--group", "second", "--json"]));
    for args in [
        vec!["--group", "second", "status", "--json"],
        vec!["status", "--group", "second", "--json"],
        vec!["status", "--group=second", "--json"],
    ] {
        let out = home.terminal_cmd(None, &args);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?}: {}", out.stderr);
        assert_eq!(json_of(&out), expected_status, "{args:?}");
    }
    home.assert_unchanged(&before_status);

    for args in [
        vec!["--group", "second", "watch", "list", "--json"],
        vec!["watch", "list", "--group", "second", "--json"],
        vec!["--group", "second", "grant", "list", "--json"],
        vec!["grant", "list", "--group", "second", "--json"],
        vec!["--group", "second", "rule", "list", "--json"],
        vec!["rule", "list", "--group", "second", "--json"],
        vec!["--group", "second", "request", "list", "--json"],
        vec!["request", "list", "--group", "second", "--json"],
    ] {
        let out = home.terminal_cmd(None, &args);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        assert!(!out.stderr.contains("warning:"), "{args:?}: {}", out.stderr);
        let _: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    }

    for args in [
        vec!["--group", "second", "mail", "inbox", "--json"],
        vec!["mail", "--group", "second", "inbox", "--json"],
        vec!["mail", "inbox", "--group", "second", "--json"],
    ] {
        let out = home.terminal_cmd(None, &args);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?}: {}", out.stderr);
        assert_eq!(
            json_of(&out)["messages"][0]["receipt"],
            second_msg["receipt"]
        );
    }

    // A joined session resolves its bound group.
    for args in [vec!["mail", "who", "--json"], vec!["status", "--json"]] {
        let mut command = home.command(Some(COLONEL));
        command.env("PATH", "").args(&args);
        let out = support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10));
        assert!(out.status.success(), "{args:?}: {out:?}");
        support::hook::assert_diagnostics(&out, &args, true);
        let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        if args.contains(&"status") {
            assert_eq!(parsed["group"], "trial");
        }
    }

    // Naming another group does not lend it to a joined session.
    let before_override = home.snapshot();
    let mut override_cmd = home.command(Some(COLONEL));
    override_cmd.args(["--group", "second", "status", "--json"]);
    let overridden =
        support::SpawnedChild::spawn(&mut override_cmd).wait_within(Duration::from_secs(10));
    refused(&overridden, "unauthorized_session");
    home.assert_unchanged(&before_override);

    // Close `second` so `trial` is the sole active group; terminal resolution works centrally
    // across commands.
    home.close_group("second");
    let before_sole = home.snapshot();
    {
        let args = ["status", "--json"];
        let out = home.terminal_cmd(None, &args);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?}: {}", out.stderr);
        assert_eq!(json_of(&out)["group"], "trial", "{args:?}");
    }

    // An unjoined agent session on a terminal must not fall back to the sole active terminal group.
    let unjoined = home.terminal_cmd(Some("unjoined-session"), &["status", "--json"]);
    terminal_refused(&unjoined, "room_required");
    assert!(unjoined.stderr.contains("--group"), "{}", unjoined.stderr);
    home.assert_unchanged(&before_sole);

    for args in [
        vec!["watch", "list", "--json"],
        vec!["grant", "list", "--json"],
        vec!["rule", "list", "--json"],
        vec!["request", "list", "--json"],
    ] {
        let out = home.terminal_cmd(None, &args);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        assert!(!out.stderr.contains("warning:"), "{args:?}: {}", out.stderr);
        json_of(&out);
    }

    let sole_inbox = home.terminal_cmd(None, &["mail", "inbox", "--json"]);
    assert!(sole_inbox.status.success(), "{}", sole_inbox.stderr);
    assert!(sole_inbox.stderr.is_empty(), "{}", sole_inbox.stderr);
    assert_eq!(
        json_of(&sole_inbox)["messages"][0]["receipt"],
        trial_msg["receipt"]
    );
}

#[test]
fn repeated_selectors_and_ambiguous_targets_are_refused_before_access() {
    use std::time::Duration;

    let home = Home::new();
    home.apply_roster("trial");
    staffed::join(&home.dir(), "second", "colonel", Some("second-colonel"));

    let before = home.snapshot();

    // A repeated `--group`, or one on a command that takes no group, refuses
    // with exit 2 before reading stdin or opening storage.
    for args in [
        vec!["--group", "trial", "status", "--group", "second", "--json"],
        vec!["--group", "trial", "status", "--group", "trial", "--json"],
        vec!["status", "--group", "trial", "--group", "trial", "--json"],
        vec!["--group", "trial", "status", "--group", "second", "--json"],
        vec![
            "--group",
            "trial",
            "mail",
            "inbox",
            "--group=trial",
            "--json",
        ],
        vec!["--group", "trial", "house", "load", "--group", "trial"],
        // Non-group commands reject explicit `--group` before reading stdin or touching disk.
        vec!["--group", "trial", "init", "--json"],
        vec!["init", "--group", "trial", "--json"],
        vec!["uninstall", "--confirm", "--group", "trial", "--json"],
        vec!["--group", "trial", "update", "--check", "--json"],
        vec!["--group", "trial", "completions", "bash"],
        vec!["completions", "bash", "--group", "trial"],
        vec!["--group", "trial", "house", "check", "--json"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        let mut command = home.command(Some(COLONEL));
        command.args(&args);
        let out = support::SpawnedChild::spawn_with_stdin(&mut command, Stdio::from(reader))
            .wait_within(Duration::from_secs(10));
        drop(writer);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    }

    // A hook given `--group` answers with `hook_usage` JSON, without reading stdin.
    let (reader, writer) = std::io::pipe().unwrap();
    let mut command = home.command(None);
    command
        .args(["--group", "trial", "hook"])
        .args(["--provider", "claude", "--event", "stop"]);
    let out = support::SpawnedChild::spawn_with_stdin(&mut command, Stdio::from(reader))
        .wait_within(Duration::from_secs(10));
    drop(writer);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "hook_usage", "{error}");

    // Two active groups make a terminal target ambiguous: every command, `mail join` included,
    // refuses before access and writes nothing.
    for args in [
        vec!["status", "--json"],
        vec!["mail", "join", "observer", "--json"],
    ] {
        let out = home.terminal_cmd(None, &args);
        terminal_refused(&out, "room_required");
        assert!(out.stderr.contains("trial"), "{args:?}: {}", out.stderr);
        assert!(out.stderr.contains("second"), "{args:?}: {}", out.stderr);
        if args == vec!["mail", "join", "observer", "--json"] {
            // The join hint must name a group ID, not a path: `parse_group_id` refuses paths.
            assert!(
                out.stderr.contains("pass --group <group-id>"),
                "{args:?}: {}",
                out.stderr
            );
            assert!(
                !out.stderr.contains("NAME|PATH"),
                "{args:?}: {}",
                out.stderr
            );
        }
    }

    home.assert_unchanged(&before);
}
