//! Local mail contracts through independent CLI processes.
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use cw_testkit::TempRoot;
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};
#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use support::SpawnedChild;
use support::{bare_group, staffed};

/// ESC with CSI, OSC closed by BEL, a lone CR, DEL and U+009B, in one line, then a second line.
const CONTROL_BODY: &str = "a\u{1b}[31mred\u{1b}]0;title\u{7}b\rc\u{7f}d\u{9b}2Je\nsecond line";

/// The same first line as a person reads it, every control written out.
const CONTROL_SHOWN: &str = "a\\u{1b}[31mred\\u{1b}]0;title\\u{7}b\\rc\\u{7f}d\\u{9b}2Je";

struct Group(TempRoot);

impl Group {
    fn new() -> Self {
        let group = Self(TempRoot::new("FORMATION").unwrap());
        bare_group::open(&group.home(), "trial");
        group
    }

    fn home(&self) -> std::path::PathBuf {
        self.0.path().join("formation-home")
    }

    fn command(&self, seat: &str) -> Command {
        let mut cmd = formation_with_home(&self.0, &self.home());
        cmd.args(["mail", "--group", "trial", "--as", seat]);
        cmd
    }

    fn run(&self, seat: &str, args: &[&str]) -> Output {
        self.command(seat).args(args).output().unwrap()
    }

    fn ok(&self, seat: &str, args: &[&str]) -> Value {
        let out = self.run(seat, args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

#[cfg(unix)]
fn python3_in_space(root: &Path) -> std::path::PathBuf {
    python3_in_space_from(root, &support::process_guard::python3())
}

#[cfg(unix)]
fn python3_in_space_from(root: &Path, source: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::symlink;

    let python_dir = root.join("python's bin with space");
    std::fs::create_dir(&python_dir).unwrap();
    let python = python_dir.join("python3");
    symlink(std::fs::canonicalize(source).unwrap(), &python).unwrap();
    let path = std::env::join_paths([python_dir.as_path()]).unwrap();
    let selected = support::process_guard::python3_from_path(path.as_os_str());
    assert_eq!(selected, python);
    assert!(selected.to_string_lossy().contains(' '));
    selected
}

#[cfg(unix)]
fn relative_path(from: &Path, to: &Path) -> std::path::PathBuf {
    let from_components: Vec<_> = from.components().collect();
    let to_components: Vec<_> = to.components().collect();
    let shared = from_components
        .iter()
        .zip(&to_components)
        .take_while(|(from, to)| from == to)
        .count();
    let mut relative = std::path::PathBuf::new();
    for _ in shared..from_components.len() {
        relative.push("..");
    }
    for component in &to_components[shared..] {
        relative.push(component.as_os_str());
    }
    relative
}

fn formation_with_home(root: &TempRoot, home: &Path) -> Command {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home);
    cmd
}

/// Whether `seat` holds an active binding in group `id`.
#[cfg(unix)]
fn in_group(home: &Path, id: &str, seat: &str) -> bool {
    let id = formation_store::GroupId::try_new(id).unwrap();
    let snapshot = formation_store::HomeStore::open(home)
        .unwrap()
        .read()
        .unwrap();
    let group = snapshot.group(&id).unwrap();
    group.seats().get(seat).unwrap().is_some()
}

fn run_ok(cmd: &mut Command) -> Value {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn expect_refusal(out: &Output, expected_code: &str, flag_hint: Option<&str>) {
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr.clone()).unwrap();
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "expected one line on stderr, got: {stderr}");
    let body: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(body["code"], expected_code);
    if let Some(hint) = flag_hint {
        let message = body["error"].as_str().unwrap();
        assert!(
            message.contains(hint),
            "expected {hint} in error message: {message}"
        );
    }
}

#[test]
fn recipient_owns_ack_and_retries_preserve_receipts() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    let names: Vec<Value> = group.ok("chief", &["who"])["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| seat["name"].clone())
        .collect();
    assert_eq!(names, ["captain", "chief", "general"]);
    let send = ["send", "captain", "--id", "alert-1", "--body", "a probe"];
    let receipt = group.ok("chief", &send);
    assert_eq!(group.ok("chief", &send), receipt);
    assert!(
        !group
            .run(
                "chief",
                &["send", "captain", "--id", "alert-1", "--body", "different"]
            )
            .status
            .success()
    );
    assert!(
        !group
            .run(
                "chief",
                &["send", "missing", "--id", "absent", "--body", "hello"]
            )
            .status
            .success()
    );
    let id = receipt["receipt"].to_string();
    assert!(!group.run("chief", &["ack", &id]).status.success());
    let read = group.ok("captain", &["inbox"]);
    assert_eq!(read["messages"][0]["body"], "a probe");
    assert_eq!(read, group.ok("captain", &["inbox"]));
    group.ok("captain", &["ack", &id]);
    group.ok("captain", &["ack", &id]);
    assert_eq!(group.ok("chief", &send)["receipt"], receipt["receipt"]);
    assert_eq!(
        group.ok("captain", &["inbox"])["messages"],
        serde_json::json!([])
    );
}

#[test]
fn mail_waits_for_an_absent_seat_and_reports_whether_it_is_held() {
    use std::process::Stdio;
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);

    let absent = group.ok(
        "chief",
        &["send", "captain", "--id", "m-1", "--body", "while away"],
    );
    assert_eq!(absent["held"], false);
    assert_eq!(absent["recipient_state"], "away");
    assert_eq!(absent["recipient_seen"], Value::Null);
    let inbox = group.ok("captain", &["inbox"]);
    assert_eq!(inbox["messages"][0]["body"], "while away");
    let sent = inbox["messages"][0]["sent"].as_str().unwrap();
    assert!(is_rfc3339_utc(sent), "sent is not RFC 3339 UTC: {sent}");
    group.ok("captain", &["ack", &absent["receipt"].to_string()]);

    let waiter = group
        .command("captain")
        .args(["inbox", "--wait", "10"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    while !held(&group.ok("chief", &["who"]), "captain") {
        assert!(start.elapsed().as_secs() < 8, "waiter never held its seat");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let waiting = group.ok(
        "chief",
        &["send", "captain", "--id", "m-2", "--body", "while waiting"],
    );
    assert_eq!(waiting["held"], true);
    assert_eq!(waiting["recipient_state"], "listening");
    assert!(is_rfc3339_utc(waiting["recipient_seen"].as_str().unwrap()));
    let read: Value = {
        let out = waiter.wait_with_output().unwrap();
        assert!(out.status.success());
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(read["messages"][0]["id"], "m-2");
}

fn is_rfc3339_utc(text: &str) -> bool {
    let shape = b"dddd-dd-ddTdd:dd:ddZ";
    text.len() == shape.len()
        && text.bytes().zip(shape).all(|(got, want)| match want {
            b'd' => got.is_ascii_digit(),
            _ => got == *want,
        })
}

fn assert_who_envelope(value: &Value) {
    let envelope = value.as_object().unwrap();
    assert_eq!(envelope.len(), 1);
    let seats = value["seats"].as_array().unwrap();
    assert_eq!(seats.len(), 3);
    for seat in seats {
        assert_eq!(seat.as_object().unwrap().len(), 6);
    }
    assert_general_row(&seats[2]);
    assert_eq!(seats[0]["name"], "captain");
    assert_eq!(seats[0]["undelivered"], 1);
    assert_eq!(seats[0]["unacknowledged"], 1);
    assert_eq!(seats[0]["held"], false);
    assert_eq!(seats[0]["recipient_state"], "away");
    assert_eq!(seats[0]["seen"], Value::Null);
    assert_eq!(seats[1]["name"], "chief");
    assert_eq!(seats[1]["undelivered"], 0);
    assert_eq!(seats[1]["unacknowledged"], 0);
    assert_eq!(seats[1]["held"], true);
    assert_eq!(seats[1]["recipient_state"], "listening");
    assert!(is_rfc3339_utc(seats[1]["seen"].as_str().unwrap()));
}

/// The general is listed in every group, with counts and no presence.
fn assert_general_row(seat: &Value) {
    assert_eq!(seat["name"], "general");
    assert_eq!(seat["undelivered"], 0);
    assert_eq!(seat["unacknowledged"], 0);
    assert_eq!(seat["held"], Value::Null);
    assert_eq!(seat["recipient_state"], Value::Null);
    assert_eq!(seat["seen"], Value::Null);
}

fn who_without_seen(value: &Value) -> Value {
    let mut stable = value.clone();
    for seat in stable["seats"].as_array_mut().unwrap() {
        seat.as_object_mut().unwrap().remove("seen");
    }
    stable
}

fn held(who: &Value, name: &str) -> bool {
    who["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == name)
        .unwrap()["held"]
        == true
}

#[test]
fn send_to_a_name_nobody_joined_lists_the_joined_seats() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    let out = group.run(
        "chief",
        &["send", "ghost", "--id", "g-1", "--body", "anyone there"],
    );
    expect_refusal(&out, "unknown_recipient", Some("captain, chief"));
}

#[test]
fn ack_takes_a_batch_and_handles_all_of_it_or_none() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    for id in ["b-1", "b-2", "b-3"] {
        group.ok("chief", &["send", "captain", "--id", id, "--body", "batch"]);
    }
    let waiting = || {
        let inbox = group.ok("captain", &["inbox"]);
        inbox["messages"].as_array().unwrap().len()
    };

    let refused = group.run("captain", &["ack", "1", "2", "9"]);
    expect_refusal(&refused, "unknown_receipt", Some("receipt 9"));
    assert_eq!(waiting(), 3);

    let ack = group.ok("captain", &["ack", "1", "2", "3"]);
    assert_eq!(
        ack,
        serde_json::json!({"acknowledged": null, "receipts": [1, 2, 3]})
    );
    assert_eq!(waiting(), 0);
}

#[test]
fn send_reads_its_body_unchanged_from_standard_input() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    let send = |id: &str, body: &[u8]| {
        let mut command = group.command("chief");
        command.args(["send", "captain", "--id", id, "--body-stdin"]);
        support::output_with_input(&mut command, group.0.path(), body)
    };

    let text = "run `make ci`\nthen \"$HOME\"\n";
    assert!(send("s-1", text.as_bytes()).status.success());
    let inbox = group.ok("captain", &["inbox"]);
    assert_eq!(inbox["messages"][0]["body"], text);

    let long = vec![b'x'; 8193];
    for (body, code) in [(&b"\xff"[..], 2), (&long, 2), (b" \n", 1)] {
        let refused = send("s-2", body);
        assert_eq!(refused.status.code(), Some(code));
        let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
        assert_eq!(error["code"], "invalid_body");
    }
}

#[test]
fn who_lists_every_joined_seat_with_undelivered_unacknowledged_held_and_seen() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    group.ok(
        "chief",
        &["send", "captain", "--id", "w-1", "--body", "pending"],
    );

    let who = group.ok("chief", &["who"]);
    let seats = who["seats"].as_array().unwrap();
    assert_eq!(seats.len(), 3);
    assert_general_row(&seats[2]);
    assert_eq!(seats[0]["name"], "captain");
    assert_eq!(seats[0]["undelivered"], 1);
    assert_eq!(seats[0]["unacknowledged"], 1);
    assert!(seats[0].get("unread").is_none());
    assert_eq!(seats[0]["held"], false);
    assert_eq!(seats[0]["recipient_state"], "away");
    assert_eq!(seats[0]["seen"], Value::Null);
    assert_eq!(seats[1]["name"], "chief");
    assert_eq!(seats[1]["undelivered"], 0);
    assert_eq!(seats[1]["unacknowledged"], 0);
    assert_eq!(seats[1]["held"], true);
    assert_eq!(seats[1]["recipient_state"], "listening");
    assert!(is_rfc3339_utc(seats[1]["seen"].as_str().unwrap()));
}

#[test]
fn concurrent_duplicate_sends_wake_a_waiter_once() {
    use std::process::Stdio;
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    let sentry = group
        .command("captain")
        .args(["inbox", "--wait", "5"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut sends = Vec::new();
    for _ in 0..4 {
        sends.push(
            group
                .command("chief")
                .args(["send", "captain", "--id", "concurrent", "--body", "hello"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
    }
    for send in sends {
        let out = send.wait_with_output().unwrap();
        assert!(out.status.success());
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["receipt"], 1);
    }
    let output = sentry.wait_with_output().unwrap();
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["messages"].as_array().unwrap().len(), 1);
    assert_eq!(value["messages"][0]["id"], "concurrent");
}

#[test]
fn named_group_mail_flow_works_with_as_and_no_key_file() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::open(&home, "trial");

    let joined_chief = run_ok(
        formation_with_home(&root, &home).args(["mail", "join", "chief", "--group", "trial"]),
    );
    assert_eq!(joined_chief["seat"], "chief");
    assert_eq!(joined_chief["rebound"], false);

    run_ok(formation_with_home(&root, &home).args(["mail", "join", "captain", "--group", "trial"]));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&home), 0o700);
        assert_eq!(mode(&home.join("formation.sqlite3")), 0o600);
    }

    let sent = run_ok(formation_with_home(&root, &home).args([
        "mail", "send", "captain", "--id", "check-1", "--body", "ready", "--group", "trial",
        "--as", "chief",
    ]));
    let receipt = sent["receipt"].to_string();

    let inbox = run_ok(
        formation_with_home(&root, &home)
            .args(["mail", "inbox", "--group", "trial", "--as", "captain"]),
    );
    assert_eq!(inbox["messages"][0]["sender"], "chief");
    assert_eq!(inbox["messages"][0]["body"], "ready");

    let ack = run_ok(formation_with_home(&root, &home).args([
        "mail", "ack", &receipt, "--group", "trial", "--as", "captain",
    ]));
    assert_eq!(ack["acknowledged"], sent["receipt"]);
}

#[test]
fn session_env_resolves_group_and_seat_without_flags() {
    for env_var in [
        "CLAUDE_CODE_SESSION_ID",
        "CODEX_THREAD_ID",
        "ANTIGRAVITY_CONVERSATION_ID",
    ] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("formation-home");
        bare_group::open(&home, "trial");

        run_ok(
            formation_with_home(&root, &home)
                .env(env_var, "session-chief-1")
                .args(["mail", "join", "chief", "--group", "trial"]),
        );
        run_ok(
            formation_with_home(&root, &home)
                .env(env_var, "session-captain-1")
                .args(["mail", "join", "captain", "--group", "trial"]),
        );
        run_ok(
            formation_with_home(&root, &home)
                .env(env_var, "session-chief-1")
                .args([
                    "mail", "send", "captain", "--id", "note-1", "--body", "ping",
                ]),
        );

        let inbox = run_ok(
            formation_with_home(&root, &home)
                .env(env_var, "session-captain-1")
                .args(["mail", "inbox"]),
        );
        assert_eq!(inbox["messages"].as_array().unwrap().len(), 1);
        assert_eq!(inbox["messages"][0]["sender"], "chief");
        assert_eq!(inbox["messages"][0]["body"], "ping");
    }
}

#[test]
fn antigravity_session_binds_mail_watch_grant_and_request_without_as() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::open(&home, "trial");
    let chief = "agy-chief-1";
    let captain = "agy-captain-1";

    run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", chief)
            .args(["mail", "join", "chief", "--group", "trial"]),
    );
    run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain)
            .args(["mail", "join", "captain", "--group", "trial"]),
    );

    let sent = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", chief).args([
            "mail", "send", "captain", "--id", "note-1", "--body", "ping",
        ]),
    );
    let receipt = sent["receipt"].to_string();
    let inbox = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain).args(["mail", "inbox"]),
    );
    assert_eq!(inbox["messages"][0]["body"], "ping");
    let ack = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain)
            .args(["mail", "ack", &receipt]),
    );
    assert_eq!(ack["acknowledged"], sent["receipt"]);

    let who = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", chief).args(["mail", "who"]),
    );
    let names: Vec<_> = who["seats"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|seat| seat["name"].as_str())
        .filter(|name| *name != "general")
        .collect();
    assert_eq!(names, ["captain", "chief"]);

    let watches = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain)
            .args(["watch", "list", "--json"]),
    );
    assert_eq!(watches["watches"].as_array().unwrap().len(), 0);

    apply_roster(&home);
    let grants = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", chief)
            .args(["grant", "list", "--json"]),
    );
    assert!(grants["grants"].as_array().unwrap().is_empty());
    let requests = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", chief)
            .args(["request", "list", "--json"]),
    );
    assert!(requests.as_array().unwrap().is_empty());

    // Naming another seat does not lend it to a joined session.
    let mut named = session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain);
    named.args(["mail", "inbox", "--as", "chief"]);
    expect_refusal(
        &named.output().unwrap(),
        "unauthorized_session",
        Some("session is bound to seat `captain`"),
    );

    for (winner_var, winner, loser) in [
        ("CLAUDE_CODE_SESSION_ID", "claude-wins", "agy-loses-claude"),
        ("CODEX_THREAD_ID", "codex-wins", "agy-loses-codex"),
    ] {
        let mut join = session_cmd(&root, &home, winner_var, winner);
        join.env("ANTIGRAVITY_CONVERSATION_ID", loser)
            .args(["mail", "join", "chief", "--group", "trial"]);
        assert_eq!(run_ok(&mut join)["seat"], "chief");
        let winner_inbox =
            run_ok(session_cmd(&root, &home, winner_var, winner).args(["mail", "inbox"]));
        assert!(winner_inbox["messages"].as_array().unwrap().is_empty());
        let mut lost = session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", loser);
        lost.args(["mail", "inbox", "--group", "trial"]);
        expect_refusal(
            &lost.output().unwrap(),
            "unauthorized_session",
            Some("session is not bound to an active seat"),
        );
    }
}

#[test]
fn unbound_session_passing_as_joined_seat_still_refuses_unauthorized_session() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::open(&home, "trial");

    run_ok(
        session_cmd(&root, &home, "CLAUDE_CODE_SESSION_ID", "bound-session")
            .args(["mail", "join", "chief", "--group", "trial"]),
    );
    let bound = run_ok(
        session_cmd(&root, &home, "CLAUDE_CODE_SESSION_ID", "bound-session")
            .args(["mail", "inbox", "--group", "trial", "--as", "chief"]),
    );
    assert_eq!(bound["messages"], serde_json::json!([]));

    let mut unbound = session_cmd(&root, &home, "CLAUDE_CODE_SESSION_ID", "unbound-session");
    unbound.args(["mail", "inbox", "--group", "trial", "--as", "chief"]);
    expect_refusal(
        &unbound.output().unwrap(),
        "unauthorized_session",
        Some("session is not bound to an active seat"),
    );
}

fn session_cmd(root: &TempRoot, home: &Path, var: &str, id: &str) -> Command {
    let mut cmd = formation_with_home(root, home);
    cmd.env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("FORMATION_GROUP")
        .env(var, id);
    cmd
}

fn apply_roster(home: &Path) {
    let roster = serde_json::json!({"seats": [
        {"name": "chief", "role": "colonel"},
        {"name": "captain", "role": "lieutenant", "workspace": "app", "reports_to": "chief"}
    ]});
    staffed::apply(home, "trial", &roster);
}

#[test]
fn missing_group_or_seat_or_unknown_room_refuses_without_creating_files() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    let no_group = formation_with_home(&root, &home)
        .args(["mail", "inbox"])
        .output()
        .unwrap();
    expect_refusal(&no_group, "room_required", Some("--group"));
    assert!(!home.exists());

    let missing_group = formation_with_home(&root, &home)
        .args(["mail", "inbox", "--group", "ghost"])
        .output()
        .unwrap();
    expect_refusal(&missing_group, "room_not_found", None);
    assert!(!home.exists());

    bare_group::open(&home, "trial");
    let no_seat = formation_with_home(&root, &home)
        .args(["mail", "inbox", "--group", "trial"])
        .output()
        .unwrap();
    expect_refusal(&no_seat, "seat_required", Some("--as"));
    assert!(!home.join("rooms").exists());
    assert!(!home.join("sessions").exists());
}

#[test]
fn second_session_rebinds_taken_seat_and_evicts_first() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::open(&home, "trial");

    let first = run_ok(
        formation_with_home(&root, &home)
            .env("CLAUDE_CODE_SESSION_ID", "sess-first")
            .args(["mail", "join", "chief", "--group", "trial"]),
    );
    assert_eq!(first["rebound"], false);
    assert_eq!(first["replaced_session"], Value::Null);

    let second = run_ok(
        formation_with_home(&root, &home)
            .env("CLAUDE_CODE_SESSION_ID", "sess-second")
            .args(["mail", "join", "chief", "--group", "trial"]),
    );
    assert_eq!(second["seat"], "chief");
    assert_eq!(second["rebound"], true);
    assert_eq!(second["replaced_session"], "sess-first");

    let evicted = formation_with_home(&root, &home)
        .env("CLAUDE_CODE_SESSION_ID", "sess-first")
        .args(["mail", "inbox"])
        .output()
        .unwrap();
    expect_refusal(&evicted, "room_required", Some("--group"));

    let active = run_ok(
        formation_with_home(&root, &home)
            .env("CLAUDE_CODE_SESSION_ID", "sess-second")
            .args(["mail", "inbox"]),
    );
    assert_eq!(active["messages"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn scribe_python_fixture_resolves_a_relative_host_path_entry() {
    use std::os::unix::fs::symlink;

    let root = TempRoot::new("FORMATION").unwrap();
    let host_tools = root.path().join("host-tools");
    std::fs::create_dir(&host_tools).unwrap();
    let host_python = host_tools.join("python3");
    symlink(
        std::fs::canonicalize(support::process_guard::python3()).unwrap(),
        &host_python,
    )
    .unwrap();

    let cwd = std::env::current_dir().unwrap();
    let relative_host_tools = relative_path(&cwd, &host_tools);
    assert!(relative_host_tools.is_relative());
    let discovered = support::process_guard::python3_from_path(relative_host_tools.as_os_str());
    assert_eq!(discovered, relative_host_tools.join("python3"));
    let python = python3_in_space_from(root.path(), &discovered);
    assert!(python.is_absolute());
    assert!(python.to_string_lossy().contains(' '));

    let home = root.path().join("formation-home");
    bare_group::linked(&home, "trial");
    let bin = root.path().join("scribe-bin");
    std::fs::create_dir(&bin).unwrap();
    let scribe = bin.join("scribe");
    support::process_guard::write_python_fixture(
        &scribe,
        &python,
        &[&bin],
        r#"import json, os, sys
assert os.environ['PATH'] == sys.argv[1]
print(json.dumps({'items': [{'id': 'trial', 'closed': None, 'seats': [
    {'name': 'captain', 'transcripts': ['session-one']}
]}]}))
"#,
    );
    assert!(!bin.join("python3").exists());

    let child = SpawnedChild::spawn(
        formation_with_home(&root, &home)
            .env("PATH", &bin)
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]),
    );
    let joined = child.wait_within(Duration::from_secs(10));
    assert_eq!(ok(&joined)["seat"], "captain");
}

/// Scribe membership can enable capture. Only a committed join to an explicitly linked
/// group may ask for it, even when a local group has the shape of a Scribe id.
#[cfg(unix)]
#[test]
fn linked_join_is_optional_and_uses_only_the_bound_session() {
    use std::os::unix::fs::PermissionsExt;
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let bin = root.path().join("scribe-bin");
    std::fs::create_dir(&bin).unwrap();
    let script = bin.join("scribe");
    let calls = bin.join("calls");
    let command = |group: &str, session: &str| {
        let mut cmd = formation_with_home(&root, &home);
        cmd.env("PATH", &bin)
            .env("CODEX_THREAD_ID", session)
            .env("ANTIGRAVITY_CONVERSATION_ID", "other-session")
            .env("UNRELATED_SETTING", "private")
            .args(["mail", "join", "--group", group]);
        cmd
    };
    let run = |cmd: &mut Command| SpawnedChild::spawn(cmd).wait_within(support::CHILD_DEADLINE);
    let join = |group: &str, session: &str| {
        let output = run(command(group, session).arg("captain"));
        assert!(output.stderr.is_empty(), "{output:?}");
        ok(&output)
    };
    bare_group::open(&home, "g-4");
    bare_group::linked(&home, "g-5");
    let scribe = |exit: u8, id: &str| {
        let body = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$PATH/calls"
[ -z "$UNRELATED_SETTING$ANTIGRAVITY_CONVERSATION_ID" ] || exit 8
case "$*" in
  *"group show "*) printf '%s\n' '{{"id":"{id}","closed":null,"seats":[]}}' ;;
  *"group join "*)
    [ -n "$CODEX_THREAD_ID" ] || exit 7
    printf 'private diagnostic\n' >&2
    exit {exit} ;;
  *) exit 9 ;;
esac
"#
        );
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    scribe(0, "g-5");
    let local = join("g-4", "local");
    assert_eq!(local["scribe"], "not_linked");
    let unnamed = run(&mut command("g-4", "local"));
    expect_refusal(&unnamed, "no_scribe_seat", Some("pass the seat"));
    let message = refusal_message(&unnamed, "no_scribe_seat");
    assert!(
        message.contains("unnamed mail join is deprecated"),
        "{message}"
    );
    assert!(message.contains("formation mail join <seat> --group <group>"));
    let absent = run(&mut command("g-absent", "local"));
    let absent_message = refusal_message(&absent, "group_not_found");
    assert!(absent_message.contains("`g-absent`"), "{absent_message}");
    assert!(!calls.exists());
    let other_group = run(command("g-5", "local").arg("captain"));
    assert!(!other_group.status.success());
    let mut headless = formation_with_home(&root, &home);
    headless
        .env("PATH", &bin)
        .args(["mail", "join", "worker", "--group", "g-5"]);
    assert_eq!(ok(&run(&mut headless))["scribe"], "no_session");
    assert!(!calls.exists());
    let first = join("g-5", "current");
    assert_eq!(first["scribe"], "joined");
    let repeat = join("g-5", "current");
    assert_eq!(repeat["generation"], first["generation"]);
    assert_eq!(repeat["scribe"], "unchanged");
    let log = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(log.lines().count(), 2, "{log}");
    assert!(
        log.contains("--provider codex group join --as=captain --author=codex -- g-5"),
        "{log}"
    );

    scribe(0, "g-51");
    assert_eq!(join("g-5", "wrong-id")["scribe"], "unconfirmed");
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 3);
    scribe(1, "g-5");
    let mut refused = command("g-5", "refused");
    refused.arg("captain");
    let result = support::on_terminal(refused);
    assert!(result.status.success());
    assert!(result.stdout.contains("Scribe did not confirm"));
    assert_eq!(result.stdout.lines().count(), 1);
    assert!(!result.stdout.contains("private") && !result.stderr.contains("private"));
    assert!(in_group(&home, "g-5", "captain"));
    let refused_calls = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(refused_calls.lines().count(), 5);
    assert_eq!(join("g-5", "refused")["scribe"], "unchanged");
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), refused_calls);
    std::fs::remove_file(script).unwrap();
    let missing = join("g-5", "missing");
    assert_eq!(missing["scribe"], "unavailable");
    assert_eq!(missing["replaced_session"], "refused");
    assert!(in_group(&home, "g-5", "captain"));
}

/// The negotiated wire form and the number of Scribe calls are both observable.
#[cfg(unix)]
#[test]
fn linked_join_negotiates_once_and_never_replays_a_write() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::linked(&home, "trial");
    let chief = formation_store::RosterSeat {
        name: "chief".to_owned(),
        role: "colonel".to_owned(),
        model: Some("astra".to_owned()),
        workspace: None,
        workspaces: Vec::new(),
        reports_to: None,
        effort: None,
        record: None,
    };
    formation_store::HomeStore::open(&home)
        .unwrap()
        .write_group(&formation_store::GroupId::try_new("trial").unwrap(), |tx| {
            tx.roster()
                .apply_seats(&[chief], 2, Some("chief"), Some(2))?;
            Ok(())
        })
        .unwrap();
    let bin = root.path().join("scribe-bin");
    std::fs::create_dir(&bin).unwrap();
    let script = bin.join("scribe");
    std::fs::write(
        &script,
        r#"#!/bin/sh
printf '%s|%s\n' "$CODEX_THREAD_ID" "$*" >> "$PATH/calls"
[ -z "$UNRELATED_SETTING$ANTIGRAVITY_CONVERSATION_ID" ] || exit 8
case "$*" in
  "group show --json -- trial") IFS= read -r reply < "$PATH/show"; printf '%s\n' "$reply" ;;
  *"group join "*)
    [ "$CODEX_THREAD_ID" != "refused" ] || exit 1
    printf '%s\n' "$CODEX_THREAD_ID" >> "$PATH/writes" ;;
  *) exit 9 ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let join = |session: &str| {
        let output = SpawnedChild::spawn(
            formation_with_home(&root, &home)
                .env("PATH", &bin)
                .env("CODEX_THREAD_ID", session)
                .env("ANTIGRAVITY_CONVERSATION_ID", "other")
                .env("UNRELATED_SETTING", "fixture")
                .args(["mail", "join", "chief", "--group", "trial"]),
        )
        .wait_within(support::CHILD_DEADLINE);
        ok(&output)
    };
    let legacy = "--as=chief --author=astra --role=colonel";
    let short = "--author=astra";
    let cases = [
        ("legacy", r#""seats":[]"#, "joined", Some(legacy)),
        (
            "false",
            r#""seatless_join":false,"seats":[]"#,
            "joined",
            Some(legacy),
        ),
        (
            "short",
            r#""seatless_join":true,"seats":[]"#,
            "joined",
            Some(short),
        ),
        (
            "refused",
            r#""seatless_join":true,"seats":[]"#,
            "unconfirmed",
            Some(short),
        ),
        (
            "legacy-held",
            r#""seats":[{"name":"chief","transcripts":["legacy-held"]}]"#,
            "unchanged",
            None,
        ),
        (
            "active",
            r#""seatless_join":true,"seats":[],"memberships":[{"session":"active","active":true,"label":"placeholder"}]"#,
            "unchanged",
            None,
        ),
        (
            "ended",
            r#""seatless_join":true,"seats":[{"name":"chief","transcripts":["ended"]}],"memberships":[{"session":"ended","active":false}]"#,
            "joined",
            Some(short),
        ),
        (
            "empty",
            r#""seatless_join":true,"seats":[{"name":"chief","transcripts":["empty"]}],"memberships":[]"#,
            "joined",
            Some(short),
        ),
        (
            "other",
            r#""seatless_join":true,"seats":[],"memberships":[{"session":"other-long","active":true}]"#,
            "joined",
            Some(short),
        ),
        (
            "current",
            r#""seatless_join":true,"seats":[{"name":"placeholder","transcripts":["past","current"]}]"#,
            "unchanged",
            None,
        ),
        (
            "prior",
            r#""seatless_join":true,"seats":[{"name":"chief","transcripts":["prior","later"]}]"#,
            "joined",
            Some(short),
        ),
    ];
    let calls = bin.join("calls");
    for (session, fields, status, flags) in cases {
        let show = format!(r#"{{"id":"trial","closed":null,{fields}}}"#);
        std::fs::write(bin.join("show"), show).unwrap();
        std::fs::write(&calls, "").unwrap();
        let first = join(session);
        assert_eq!(first["scribe"], status, "{session}: {first}");
        assert_eq!(first["seat"], "chief");
        let mut expected = "|group show --json -- trial\n".to_owned();
        if let Some(flags) = flags {
            expected.push_str(&format!(
                "{session}|--provider codex group join {flags} -- trial\n"
            ));
        }
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap(),
            expected,
            "{session}"
        );
        if matches!(session, "short" | "refused" | "active") {
            let writes = std::fs::read(bin.join("writes")).unwrap();
            let repeat = join(session);
            assert_eq!(repeat["generation"], first["generation"]);
            assert_eq!(repeat["scribe"], "unchanged");
            assert_eq!(std::fs::read_to_string(&calls).unwrap(), expected);
            assert_eq!(std::fs::read(bin.join("writes")).unwrap(), writes);
        }
    }
    for (index, show) in [
        "not json",
        r#"["trial",null,[],true]"#,
        r#"{"id":"trial","closed":null,"seats":[["name",["prior"]]],"seatless_join":true}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"memberships":[["a",true]]}"#,
        r#"{"id":"trial-long","closed":null,"seats":[],"seatless_join":true}"#,
        r#"{"id":"trial","closed":"yesterday","seats":[],"seatless_join":true}"#,
        r#"{"id":"trial","seats":[],"seatless_join":true}"#,
        r#"{"id":"trial","closed":null,"seatless_join":true}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":null}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":"true"}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":1}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"memberships":null}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"memberships":[{"session":"","active":true}]}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"memberships":[{"session":"a","active":"true"}]}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"memberships":[{"active":true}]}"#,
        r#"{"id":"trial","closed":null,"seats":[{"name":"label","transcripts":[""]}],"seatless_join":true}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"memberships":[{"session":"a"}]}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"memberships":[{"session":null,"active":true}]}"#,
        r#"{"id":"trial","closed":null,"seats":[],"seatless_join":true,"seatless_join":false}"#,
    ].iter().enumerate() {
        std::fs::write(bin.join("show"), show).unwrap();
        std::fs::write(&calls, "").unwrap();
        let result = join(&format!("bad-{index}"));
        assert_eq!(result["scribe"], "unconfirmed", "{show}");
        assert_eq!(std::fs::read_to_string(&calls).unwrap(), "|group show --json -- trial\n");
        assert!(in_group(&home, "trial", "chief"));
    }
}

#[cfg(unix)]
#[test]
fn join_resolves_scribe_seats_and_refuses_missing_or_ambiguous_results() {
    use std::os::unix::fs::PermissionsExt;
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::linked(&home, "trial");
    bare_group::linked(&home, "shift");
    let bin = root.path().join("scribe-bin");
    std::fs::create_dir(&bin).unwrap();
    let scribe = bin.join("scribe");
    let fixture = |body: &str| {
        std::fs::write(&scribe, format!("#!/bin/sh\nprintf '%s' '{body}'\n")).unwrap();
        std::fs::set_permissions(&scribe, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let join = || {
        let mut cmd = formation_with_home(&root, &home);
        cmd.env("PATH", &bin)
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]);
        SpawnedChild::spawn(&mut cmd).wait_within(support::CHILD_DEADLINE)
    };
    let warning = "warning: unnamed mail join is deprecated. \
                   Use formation mail join <seat> --group <group>.";
    let placeholder = r#"{"id":"trial","closed":null,"seatless_join":true,
        "memberships":[{"label":"chief","session":"session-one","active":true}],
        "seats":[{"name":"placeholder","transcripts":["session-one"]}]}"#;
    fixture(r#"{"items":[["trial",null,[{"name":"chief","transcripts":["session-one"]}]]]}"#);
    expect_refusal(&join(), "scribe_unavailable", None);
    fixture(&format!(r#"{{"items":[{placeholder}]}}"#));
    expect_refusal(&join(), "no_scribe_seat", None);
    assert!(!in_group(&home, "trial", "placeholder"));
    assert!(!in_group(&home, "trial", "chief"));
    fixture(&format!(
        r#"{{"items":[{}]}}"#,
        placeholder.replacen("true", "null", 1)
    ));
    expect_refusal(&join(), "scribe_unavailable", None);
    let named = r#"{"id":"shift","closed":null,"seatless_join":false,
        "seats":[{"name":"captain","transcripts":["session-one"]}]}"#;
    fixture(&format!(r#"{{"items":[{placeholder},{named}]}}"#));
    let joined = join();
    assert_eq!(ok(&joined)["seat"], "captain");
    assert_eq!(joined.stderr, format!("{warning}\n").as_bytes());
    fixture(
        r#"{"items":[{"id":"trial","closed":"yesterday","seats":[{"name":"old","transcripts":["session-one"]}]},{"id":"shift","closed":null,"seats":[{"name":"captain","transcripts":["session-one"]}]}]}"#,
    );
    assert_eq!(ok(&join())["seat"], "captain");
    assert!(in_group(&home, "shift", "captain"));
    assert!(!in_group(&home, "trial", "old"));
    fixture(
        r#"{"items":[{"id":"shift","closed":"yesterday","seats":[{"name":"old","transcripts":["session-one"]}]}]}"#,
    );
    expect_refusal(&join(), "no_scribe_seat", Some("pass the seat"));
    fixture(
        r#"{"items":[{"id":"one","closed":null,"seats":[{"name":"chief","transcripts":["session-one"]}]},{"id":"two","closed":null,"seats":[{"name":"captain","transcripts":["session-one"]}]}]}"#,
    );
    expect_refusal(&join(), "no_scribe_seat", None);
    std::fs::write(&scribe, "#!/bin/sh\nprintf 'failed\\nmore' >&2\nexit 1\n").unwrap();
    let failed = join();
    expect_refusal(
        &failed,
        "scribe_unavailable",
        Some("formation mail join <seat> --group <group>"),
    );
    let message = refusal_message(&failed, "scribe_unavailable");
    assert!(message.contains("failed"), "{message}");
    fixture("not json");
    expect_refusal(&join(), "scribe_unavailable", None);
    std::fs::remove_file(&scribe).unwrap();
    let missing = join();
    expect_refusal(
        &missing,
        "scribe_unavailable",
        Some("formation mail join <seat> --group <group>"),
    );
    let message = refusal_message(&missing, "scribe_unavailable");
    assert!(
        message.contains("warning: unnamed mail join is deprecated."),
        "{message}"
    );
    assert_eq!(
        message
            .matches("formation mail join <seat> --group <group>")
            .count(),
        1
    );
    assert!(
        message.contains("failed to start scribe lookup"),
        "{message}"
    );
    assert!(
        message.contains(&std::io::Error::from_raw_os_error(libc::ENOENT).to_string()),
        "{message}"
    );
    assert_eq!(
        run_ok(
            formation_with_home(&root, &home)
                .env("PATH", &bin)
                .args(["mail", "join", "captain", "--group", "trial"])
        )["seat"],
        "captain"
    );
}

#[cfg(unix)]
#[test]
fn unnamed_join_resolves_only_eligible_scribe_memberships() {
    use std::os::unix::fs::PermissionsExt;

    for (selected, multiple) in [(true, false), (true, true), (false, false), (false, true)] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("formation-home");
        bare_group::linked(&home, "trial");
        bare_group::linked(&home, "shift");
        let bin = root.path().join("scribe-bin");
        std::fs::create_dir(&bin).unwrap();
        let scribe = bin.join("scribe");
        let other = if multiple { "shift" } else { "unrelated" };
        let body = format!(
            r#"{{"items":[{{"id":"trial","closed":null,"seats":[{{"name":"chief","transcripts":["session-one"]}}]}},{{"id":"{other}","closed":null,"seats":[{{"name":"captain","transcripts":["session-one"]}}]}}]}}"#
        );
        let script = format!(
            r#"#!/bin/sh
[ "$*" = "group list --json" ] || exit 7
[ -z "${{UNRELATED_SETTING+x}}${{OPENAI_API_KEY+x}}${{CLAUDE_CODE_SESSION_ID+x}}" ] || exit 8
[ "$SCRIBE_ROOT" = "$PATH/store" ] || exit 9
printf '%s' '{body}'
"#
        );
        std::fs::write(&scribe, script).unwrap();
        std::fs::set_permissions(&scribe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut join = formation_with_home(&root, &home);
        join.env("PATH", &bin)
            .env("SCRIBE_ROOT", bin.join("store"))
            .env("UNRELATED_SETTING", "fixture")
            .env("OPENAI_API_KEY", "fixture")
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]);
        if selected {
            join.args(["--group", "trial"]);
        }
        let output = SpawnedChild::spawn(&mut join).wait_within(support::CHILD_DEADLINE);
        if multiple && !selected {
            expect_refusal(&output, "ambiguous_scribe_seat", Some("trial/chief"));
            expect_refusal(&output, "ambiguous_scribe_seat", Some("shift/captain"));
            assert!(!in_group(&home, "trial", "chief"));
            assert!(!in_group(&home, "shift", "captain"));
        } else {
            let result = ok(&output);
            assert_eq!(result["group"], "trial");
            assert_eq!(result["seat"], "chief");
            assert!(in_group(&home, "trial", "chief"));
            assert!(!in_group(&home, "shift", "captain"));
        }
    }
    // A selected legacy group (no `seatless_join`) resolves despite a
    // different ineligible item with an invalid capability, while the same
    // malformed record is refused when it is eligible (no `--group`).
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::linked(&home, "trial");
    bare_group::linked(&home, "shift");
    let bin = root.path().join("scribe-bin");
    std::fs::create_dir(&bin).unwrap();
    let scribe = bin.join("scribe");
    let body = r#"{"items":[
        {"id":"trial","closed":null,
         "seats":[{"name":"chief","transcripts":["session-one"]}]},
        {"id":"shift","closed":null,"seatless_join":null,
         "seats":[{"name":"captain","transcripts":["session-one"]}]}]}"#;
    let script = format!(
        r#"#!/bin/sh
[ "$*" = "group list --json" ] || exit 7
printf '%s' '{body}'
"#
    );
    std::fs::write(&scribe, script).unwrap();
    std::fs::set_permissions(&scribe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let join = |group: Option<&str>| {
        let mut cmd = formation_with_home(&root, &home);
        cmd.env("PATH", &bin)
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]);
        if let Some(group) = group {
            cmd.args(["--group", group]);
        }
        SpawnedChild::spawn(&mut cmd).wait_within(support::CHILD_DEADLINE)
    };
    expect_refusal(&join(None), "scribe_unavailable", None);
    let result = ok(&join(Some("trial")));
    assert_eq!(result["group"], "trial");
    assert_eq!(result["seat"], "chief");
    assert!(in_group(&home, "trial", "chief"));
    assert!(!in_group(&home, "shift", "captain"));
}

#[cfg(unix)]
#[test]
fn interrupted_scribe_lookup_reaps_the_group_without_joining() {
    for signal in [libc::SIGINT, libc::SIGTERM] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("formation-home");
        bare_group::linked(&home, "shift");
        let bin = root.path().join("scribe-bin");
        let ready = root.path().join("ready");
        let stopped = root.path().join("stopped");
        let python = python3_in_space(root.path());
        std::fs::create_dir(&bin).unwrap();
        let scribe = bin.join("scribe");
        support::process_guard::write_python_fixture(
            &scribe,
            &python,
            &[&ready, &stopped],
            r#"import os, signal, sys
ready, stopped = sys.argv[1:3]
r, w = os.pipe()
child = os.fork()
if child == 0:
    os.close(r)
    def stop_child(signum, frame):
        open(stopped, 'w').close()
        os._exit(0)
    signal.signal(signal.SIGTERM, stop_child)
    signal.alarm(8)
    os.write(w, b'x')
    while True:
        signal.pause()
os.close(w)
os.read(r, 1)
def stop_leader(signum, frame):
    os.waitpid(child, 0)
    os._exit(0)
signal.signal(signal.SIGTERM, stop_leader)
signal.alarm(8)
with open(ready, 'w') as f:
    f.write(str(os.getpid()))
while True:
    signal.pause()
"#,
        );
        assert!(!bin.join("python3").exists());
        let mut join = SpawnedChild::spawn(
            formation_with_home(&root, &home)
                .env("PATH", &bin)
                .env("CLAUDE_CODE_SESSION_ID", "session-one")
                .args(["mail", "join"]),
        );
        let pid: libc::pid_t = join.until(Duration::from_secs(5), || {
            std::fs::read_to_string(&ready).ok()?.parse().ok()
        });
        // SAFETY: the test owns this live Formation process and sends a termination signal.
        let join_pid = libc::pid_t::try_from(join.pid()).unwrap();
        assert_eq!(unsafe { libc::kill(join_pid, signal) }, 0);
        let output = join.wait_within(Duration::from_secs(5));
        assert!(!output.status.success());
        assert!(
            stopped.exists(),
            "Scribe descendant did not receive SIGTERM"
        );
        // SAFETY: signal zero only queries whether the former child PID remains.
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
        assert!(!in_group(&home, "shift", "captain"));
    }
}

#[cfg(unix)]
#[test]
fn scribe_capture_refuses_overflow_and_sweeps_pipe_holders() {
    use support::process_guard::ProcessGuard;
    const DEADLINE: Duration = Duration::from_secs(5);
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::linked(&home, "shift");
    let bin = root.path().join("scribe-bin");
    let python = python3_in_space(root.path());
    std::fs::create_dir(&bin).unwrap();
    let scribe = bin.join("scribe");
    assert!(!bin.join("python3").exists());
    // Every fixture bounds its own life, so a regression cannot leave it running.
    let fixture = |pidfile: &Path, body: &str| {
        support::process_guard::write_python_fixture(
            &scribe,
            &python,
            &[pidfile],
            &format!(
                "import os, signal\nsignal.alarm(10)\n{}\n{body}\n",
                support::process_guard::RECORD_IDENTITY_PY
            ),
        );
    };
    let join = || {
        let mut cmd = formation_with_home(&root, &home);
        cmd.env("PATH", &bin)
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]);
        cmd
    };
    for (stream, size) in [("stdout", 4 * 1024 * 1024 + 1), ("stderr", 64 * 1024 + 1)] {
        let writer = ProcessGuard::new(root.path().join(format!("{stream}.pid")));
        fixture(
            writer.path(),
            &format!(
                "import sys\n\
             record_identity(sys.argv[1])\n\
             sys.{stream}.buffer.write(b'x' * {size})"
            ),
        );
        let out = SpawnedChild::spawn(&mut join()).wait_within(DEADLINE);
        assert!(writer.pid().is_some(), "the fixture never started");
        expect_refusal(&out, "scribe_unavailable", Some("exceeded"));
        assert!(!in_group(&home, "shift", "captain"));
    }
    // The leader waits until its child holds both inherited streams before exiting.
    // Successful JSON collection requires the supervisor to close those streams first.
    // The holder records its PID and ends on its own alarm. When supervision regresses, the
    // deadline fails the test and the alarm ends the holder.
    let holder = ProcessGuard::new(root.path().join("holder.pid"));
    fixture(
        holder.path(),
        r#"import select, sys
r, w = os.pipe()
if os.fork() == 0:
    os.close(r)
    record_identity(sys.argv[1])
    os.write(w, b'x')
    os.close(w)
    signal.alarm(8)
    while True:
        signal.pause()
os.close(w)
if not select.select([r], [], [], 5)[0]:
    os._exit(1)
os.read(r, 1)
os.close(r)
sys.stdout.write('{"items":[{"id":"shift","closed":null,'
                 '"seats":[{"name":"captain","transcripts":["session-one"]}]}]}')"#,
    );
    let out = SpawnedChild::spawn(&mut join()).wait_within(DEADLINE);
    assert_eq!(ok(&out)["seat"], "captain");
    assert!(holder.pid().is_some(), "the pipe holder never started");
    // The holder may linger as a zombie until its adoptive parent waits; only a running holder
    // outlives the join.
    assert!(
        holder.exited_within(Duration::from_secs(2)),
        "the pipe holder outlived the join: {:?}",
        holder.state()
    );
    assert!(in_group(&home, "shift", "captain"));
}

#[cfg(unix)]
#[test]
fn inbox_streams_a_reply_larger_than_a_pipe_and_keeps_refusal_exit_codes() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    // Twelve bodies at the 8192-byte limit: the inbox reply is well over a 64 KiB pipe buffer.
    let body = "x".repeat(8000);
    for id in 1..=12 {
        group.ok(
            "chief",
            &[
                "send",
                "captain",
                "--id",
                &format!("m-{id}"),
                "--body",
                &body,
            ],
        );
    }
    let out = SpawnedChild::spawn(group.command("captain").arg("inbox"))
        .wait_within(Duration::from_secs(10));
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.len() > 64 * 1024, "reply fits one pipe buffer");
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["messages"].as_array().unwrap().len(), 12);

    let refused = SpawnedChild::spawn(group.command("nobody").arg("inbox"))
        .wait_within(Duration::from_secs(10));
    expect_refusal(
        &refused,
        "unknown_seat",
        Some("formation mail join nobody --group trial"),
    );
}

#[cfg(unix)]
#[test]
fn mail_log_show_sent_and_status_refuse_unjoined_seats_with_join_remedy() {
    let group = Group::new();
    group.ok("alpha", &["join", "alpha"]);

    let remedy = "seat `ghost` has not joined group `trial`; \
                  run `formation mail join ghost --group trial` from the seat's session first";
    for args in [&["log", "--json"][..], &["show", "1", "--json"]] {
        let refused = group.run("ghost", args);
        expect_refusal(&refused, "unknown_seat", Some(remedy));
        let body: Value = serde_json::from_slice(&refused.stderr).unwrap();
        assert_eq!(body["error"], remedy, "{args:?}");
    }

    let inactive = "seat `ghost` is not an active seat in group `trial`; \
                    run `formation mail join ghost --group trial` from the seat's session first";
    let sent = group.run("ghost", &["sent", "--json"]);
    expect_refusal(&sent, "unknown_seat", Some(inactive));
    let body: Value = serde_json::from_slice(&sent.stderr).unwrap();
    assert_eq!(body["error"], inactive, "sent");

    let mut status = formation_with_home(&group.0, &group.home());
    status.args(["status", "--group", "trial", "--as", "ghost", "--json"]);
    let refused = SpawnedChild::spawn(&mut status).wait_within(Duration::from_secs(10));
    expect_refusal(&refused, "unknown_seat", Some(remedy));
    let body: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(body["error"], remedy, "status");
}

#[cfg(unix)]
#[test]
fn a_waiting_inbox_read_is_cut_off_at_the_caller_deadline_and_reaped() {
    let group = Group::new();
    group.ok("captain", &["join", "captain"]);
    // An empty inbox read waits up to 30 seconds for mail; the caller's deadline is far shorter.
    let reader = SpawnedChild::spawn(group.command("captain").args(["inbox", "--wait", "30"]));
    let pid = reader.pid();
    let timeout = Duration::from_millis(100);
    let start = std::time::Instant::now();
    let failure = match std::panic::catch_unwind(|| reader.wait_within(timeout)) {
        Err(failure) => failure,
        Ok(_) => panic!("the wait must time out"),
    };
    let message = failure
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| failure.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic");
    assert_eq!(
        message,
        format!("child or output did not finish within {timeout:?}")
    );
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_child_reaped(pid);
}

#[cfg(unix)]
fn assert_child_reaped(pid: u32) {
    let mut status = 0;
    // SAFETY: pid names our former child and status is a valid out pointer.
    let result = unsafe {
        libc::waitpid(
            libc::pid_t::try_from(pid).unwrap(),
            &mut status,
            libc::WNOHANG,
        )
    };
    assert_eq!(result, -1, "child was not reaped");
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}

#[cfg(unix)]
#[test]
fn scribe_fixture_records_identity_without_proc_or_the_ambient_path() {
    use support::process_guard::ProcessGuard;
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    bare_group::linked(&home, "shift");
    let bin = root.path().join("scribe-bin");
    // An absolute interpreter, so a current-directory `python3` still runs under the fixture PATH.
    let python = python3_in_space(root.path());
    std::fs::create_dir(&bin).unwrap();
    assert!(!bin.join("python3").exists());
    let guard = ProcessGuard::new(root.path().join("recorded.pid"));
    // Refuse /proc, as a host without it does, so the recorder falls back to `ps`.
    support::process_guard::write_python_fixture(
        &bin.join("scribe"),
        &python,
        &[guard.path()],
        &format!(
            "import builtins, os, signal, sys\nsignal.alarm(10)\n{}\n\
             real_open = builtins.open\n\
             def refuse_proc(path, *args, **kwargs):\n\
            \x20   if str(path).startswith('/proc/'):\n\
            \x20       raise FileNotFoundError(path)\n\
            \x20   return real_open(path, *args, **kwargs)\n\
             builtins.open = refuse_proc\n\
             record_identity(sys.argv[1])\n\
             sys.stdout.write('{{\"items\":[{{\"id\":\"shift\",\"closed\":null,'\n\
                              '\"seats\":[{{\"name\":\"captain\",'\n\
                              '\"transcripts\":[\"session-one\"]}}]}}]}}')\n",
            support::process_guard::RECORD_IDENTITY_PY
        ),
    );
    let out = SpawnedChild::spawn(
        formation_with_home(&root, &home)
            .env("PATH", &bin)
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]),
    )
    .wait_within(Duration::from_secs(5));
    assert_eq!(ok(&out)["seat"], "captain");
    let text = std::fs::read_to_string(guard.path()).unwrap();
    let Some((pid, token)) = text.split_once(' ') else {
        panic!("not a pid and a token: {text:?}");
    };
    assert!(pid.parse::<u32>().is_ok(), "{text:?}");
    assert!(!token.trim().is_empty(), "{text:?}");
}

fn ok(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn refusal_message(out: &Output, code: &str) -> String {
    expect_refusal(out, code, None);
    let line = String::from_utf8(out.stderr.clone()).unwrap();
    let body: Value = serde_json::from_str(line.trim()).unwrap();
    body["error"].as_str().unwrap().to_owned()
}

/// Run a mail verb with `FORMATION_FORMAT` set and stdout piped.
fn piped_with(group: &Group, seat: &str, format: Option<&str>, args: &[&str]) -> Output {
    let mut cmd = group.command(seat);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    cmd.args(args).output().unwrap()
}

/// Run a mail verb with stdout on a real terminal.
#[cfg(unix)]
fn on_terminal(
    group: &Group,
    seat: &str,
    format: Option<&str>,
    args: &[&str],
) -> support::OnTerminal {
    let mut cmd = group.command(seat);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    cmd.args(args);
    support::on_terminal(cmd)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[cfg(unix)]
#[test]
fn a_terminal_gets_human_output_for_every_verb_and_json_overrides_a_human_preference() {
    let group = Group::new();
    let join = on_terminal(&group, "chief", None, &["join", "chief"]);
    assert!(join.status.success(), "{}", join.stderr);
    assert_eq!(
        join.stdout,
        "Joined group trial as chief. No Scribe link.\n"
    );
    assert!(
        join.stderr.contains("joined without a host session")
            && join.stderr.contains("formation mail inbox"),
        "{}",
        join.stderr
    );
    assert_eq!(join.stderr.lines().count(), 1, "{}", join.stderr);
    group.ok("captain", &["join", "captain"]);

    let send = on_terminal(
        &group,
        "chief",
        None,
        &["send", "captain", "--id", "t-1", "--body", "first\nsecond"],
    );
    assert_eq!(
        send.stdout,
        "Stored t-1 as receipt 1; the recipient is away and must be woken\n"
    );

    let who = on_terminal(&group, "chief", None, &["who"]);
    let lines: Vec<&str> = who.stdout.lines().collect();
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        ["SEAT", "STATE", "SEEN", "UNDELIVERED", "UNACKNOWLEDGED"]
    );
    assert_eq!(
        lines[1].split_whitespace().collect::<Vec<_>>(),
        ["captain", "away", "-", "1", "1"]
    );
    let chief = lines[2].split_whitespace().collect::<Vec<_>>();
    assert_eq!(chief[..2], ["chief", "listening"]);
    assert_eq!(chief[3..], ["0", "0"]);
    assert_eq!(
        lines[3].split_whitespace().collect::<Vec<_>>(),
        ["general", "-", "-", "0", "0"]
    );
    // The counts sit under the right edge of their headers.
    assert!(lines[0].ends_with("UNACKNOWLEDGED") && lines[3].ends_with("              0"));
    assert!(serde_json::from_str::<Value>(&who.stdout).is_err());

    let inbox = on_terminal(&group, "captain", None, &["inbox"]);
    let header = inbox.stdout.lines().next().unwrap();
    let parts: Vec<&str> = header.split("  ").collect();
    assert_eq!(parts.len(), 5, "{header}");
    assert_eq!(parts[0], "#1");
    assert_eq!(parts[2], "chief → captain");
    assert_eq!(parts[3], "stored");
    assert_eq!(parts[4], "id t-1");
    assert!(inbox.stdout.contains("\n  first\n  second\n"));

    let sent = on_terminal(&group, "chief", None, &["sent"]);
    let header: Vec<&str> = sent
        .stdout
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(header, ["RECEIPT", "TIME", "TO", "STATE", "ID"]);

    let ack = on_terminal(&group, "captain", None, &["ack", "1"]);
    assert_eq!(ack.stdout, "Acknowledged receipt 1\n");

    let empty = on_terminal(&group, "captain", None, &["inbox"]);
    assert!(empty.stdout.is_empty());
    assert_eq!(empty.stderr, "No unacknowledged mail.\n");

    for preference in [None, Some("human"), Some("auto"), Some("unrecognized")] {
        let expected = on_terminal(&group, "chief", preference, &["who"]);
        assert!(expected.stdout.starts_with("SEAT"), "{preference:?}");
    }
    for (preference, args) in [
        (None, &["who", "--json"][..]),
        (Some("human"), &["who", "--json"]),
        (Some("human"), &["--json", "who"]),
        (Some("json"), &["who"]),
        (Some("JSON"), &["who"]),
    ] {
        let json = on_terminal(&group, "chief", preference, args);
        let value: Value = serde_json::from_str(&json.stdout).unwrap();
        assert_eq!(
            value["seats"].as_array().unwrap().len(),
            3,
            "{preference:?}"
        );
    }
    let json_sent = on_terminal(&group, "chief", Some("human"), &["sent", "--json"]);
    let value: Value = serde_json::from_str(&json_sent.stdout).unwrap();
    assert_eq!(value["total"], 1);
    assert_eq!(value["truncated"], false);
}

#[test]
fn human_mail_shows_control_characters_as_escapes_and_json_keeps_them() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    group.ok("captain", &["join", "captain"]);
    group.ok(
        "chief",
        &["send", "captain", "--id", "c-1", "--body", CONTROL_BODY],
    );
    group.ok(
        "chief",
        &[
            "send",
            "captain",
            "--id",
            "c-2",
            "--body",
            "plain\nlines\there",
        ],
    );
    // A line separator and a direction mark are shown as escapes, never acted on.
    let marks = "a\u{2028}b\u{202e}c\u{2066}d";
    group.ok(
        "chief",
        &["send", "captain", "--id", "c-3", "--body", marks],
    );

    for args in [
        &["inbox"][..],
        &["show", "1"],
        &["log", "--full"],
        &["log", "--threads", "--full"],
    ] {
        let out = piped_with(&group, "captain", Some("human"), args);
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        let shown = text(&out.stdout);
        assert!(
            shown.contains(CONTROL_SHOWN) && shown.contains("second line"),
            "{args:?}: {shown:?}"
        );
        assert!(!shown.contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}']));
        assert!(
            !shown.contains(['\u{2028}', '\u{202e}', '\u{2066}']),
            "{args:?}: {shown:?}"
        );
        if args[0] == "show" {
            continue; // `show 1` holds only the first thread.
        }
        assert!(
            shown.contains(r"a\u{2028}b\u{202e}c\u{2066}d"),
            "{args:?}: {shown:?}"
        );
        // Every body line is indented under its header, so none can pass for one.
        assert!(
            shown.contains("\n  plain\n  lines\there\n"),
            "{args:?}: {shown:?}"
        );
    }
    // The stored record and decoded JSON are unchanged; the raw JSON writes DEL, C1 and the
    // marks as `\u` escapes, so a terminal shown it cannot act on them.
    for verb in ["inbox", "log"] {
        let json = group.ok("captain", &[verb, "--json"]);
        let sent = json["messages"].as_array().unwrap();
        let stored = sent.iter().find(|message| message["id"] == "c-1").unwrap();
        assert_eq!(stored["body"], CONTROL_BODY, "{verb}");
        let stored = sent.iter().find(|message| message["id"] == "c-3").unwrap();
        assert_eq!(stored["body"], marks, "{verb}");
        let raw = text(&piped_with(&group, "captain", None, &[verb, "--json"]).stdout);
        assert!(
            !raw.contains(['\u{7f}', '\u{9b}', '\u{2028}', '\u{202e}', '\u{2066}']),
            "{verb}: {raw:?}"
        );
    }
}

#[test]
fn piped_output_keeps_the_json_envelopes_and_every_verb_accepts_json() {
    let group = Group::new();
    let joined = run_ok(group.command("chief").args(["join", "chief"]));
    let joined_flag = run_ok(group.command("chief").args(["join", "chief", "--json"]));
    assert_eq!(joined, joined_flag);
    assert_eq!(joined["seat"], "chief");
    assert_eq!(joined["rebound"], false);
    assert_eq!(joined["group"], "trial");
    group.ok("captain", &["join", "captain"]);

    let send = ["send", "captain", "--id", "p-1", "--body", "hello"];
    let sent = run_ok(group.command("chief").args(send));
    let again = run_ok(group.command("chief").args(send).arg("--json"));
    assert_eq!(sent, again);
    assert_eq!(sent["receipt"], 1);
    assert_eq!(sent["held"], false);

    for (verb, key) in [(&["who"][..], "seats"), (&["inbox"][..], "messages")] {
        let seat = if verb == ["who"] { "chief" } else { "captain" };
        let plain = run_ok(group.command(seat).args(verb));
        let flagged = run_ok(group.command(seat).args(verb).arg("--json"));
        let setting = run_ok(
            group
                .command(seat)
                .env("FORMATION_FORMAT", "json")
                .args(verb),
        );
        let unknown = run_ok(
            group
                .command(seat)
                .env("FORMATION_FORMAT", "pretty")
                .args(verb),
        );
        assert!(plain[key].is_array());
        if key == "seats" {
            for who in [&plain, &flagged, &setting, &unknown] {
                assert_who_envelope(who);
                assert_eq!(who_without_seen(&plain), who_without_seen(who));
            }

            let mut later_seen = plain.clone();
            later_seen["seats"][1]["seen"] = "2020-01-01T00:00:00Z".into();
            assert_who_envelope(&later_seen);
            assert_ne!(plain["seats"][1]["seen"], later_seen["seats"][1]["seen"]);
            assert_eq!(who_without_seen(&plain), who_without_seen(&later_seen));
        } else {
            assert_eq!(plain, flagged);
            assert_eq!(plain, setting);
            assert_eq!(plain, unknown);
        }
    }
    let inbox = run_ok(group.command("captain").arg("inbox"));
    assert_eq!(inbox["messages"][0]["body"], "hello");
    assert_eq!(inbox["messages"][0]["receipt"], 1);

    let human = piped_with(&group, "captain", Some("human"), &["inbox"]);
    assert!(text(&human.stdout).starts_with("#1  "));
    assert!(text(&human.stdout).contains("  chief → captain  stored  id p-1\n  hello\n"));

    let tsv = group.run("chief", &["sent"]);
    assert!(text(&tsv.stdout).starts_with("1\tp-1\tcaptain\t"));
    let envelope: Value =
        serde_json::from_slice(&group.run("chief", &["sent", "--json"]).stdout).unwrap();
    assert_eq!(envelope["messages"][0]["id"], "p-1");
    assert_eq!(envelope["total"], 1);
    assert_eq!(envelope["truncated"], false);

    let ack = run_ok(group.command("captain").args(["ack", "1"]));
    let ack_flag = run_ok(group.command("captain").args(["ack", "1", "--json"]));
    assert_eq!(ack, ack_flag);
    assert_eq!(ack["acknowledged"], 1);
}

#[test]
fn failures_are_one_plain_line_for_a_person_and_one_json_object_for_a_machine() {
    let group = Group::new();
    let unset = |format: Option<&str>, extra: &[&str]| {
        let mut cmd = formation_with_home(&group.0, &group.home());
        cmd.args(["mail", "who"]).args(extra);
        if let Some(format) = format {
            cmd.env("FORMATION_FORMAT", format);
        }
        cmd.output().unwrap()
    };
    let message = "group required: pass --group or set FORMATION_GROUP";
    for (format, extra) in [
        (None, &[][..]),
        (None, &["--json"]),
        (Some("json"), &[]),
        (Some("human"), &["--json"]),
    ] {
        let out = unset(format, extra);
        assert_eq!(refusal_message(&out, "room_required"), message);
        let line = text(&out.stderr);
        let body: Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(body.as_object().unwrap().len(), 2);
    }
    let out = unset(Some("human"), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(text(&out.stderr), format!("error: {message}\n"));
}

#[cfg(unix)]
#[test]
fn failures_on_a_terminal_are_plain_unless_json_is_asked_for() {
    let group = Group::new();
    group.ok("chief", &["join", "chief"]);
    let args = ["send", "nobody", "--id", "x-1", "--body", "hi"];
    let human = on_terminal(&group, "chief", None, &args);
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    assert!(human.stderr.starts_with("error: "), "{}", human.stderr);
    assert_eq!(human.stderr.lines().count(), 1);
    assert!(
        human.stderr.contains("not an active seat"),
        "{}",
        human.stderr
    );

    let mut flagged = args.to_vec();
    flagged.push("--json");
    let machine = on_terminal(&group, "chief", Some("human"), &flagged);
    assert_eq!(machine.status.code(), Some(1));
    assert!(machine.stdout.is_empty());
    let body: Value = serde_json::from_str(machine.stderr.trim()).unwrap();
    assert_eq!(body["code"], "unknown_recipient");
    assert_eq!(machine.stderr.lines().count(), 1);
}

#[cfg(unix)]
#[test]
fn a_join_returns_its_group_and_seat_and_writes_only_the_database() {
    use formation_store::{GroupId, HomeStore, SessionId};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    let run = |session: Option<&str>, args: &[&str]| {
        let mut cmd = formation_with_home(&root, &home);
        cmd.env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env_remove("FORMATION_GROUP");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd.arg("mail").args(args);
        SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10))
    };

    // Unnamed discovery over an explicit unknown group gets the same refusal,
    // before any Scribe lookup and without creating the home database.
    let unnamed_absent = run(Some("sess-1"), &["join", "--group", "g-23"]);
    expect_refusal(&unnamed_absent, "group_not_found", None);
    assert!(!home.join("formation.sqlite3").exists());

    // A join never creates a group: an unknown ID is refused before anything is written.
    let unknown = run(Some("sess-1"), &["join", "chief", "--group", "g-23"]);
    expect_refusal(&unknown, "group_not_found", None);
    let refusal = text(&unknown.stderr);
    assert!(refusal.contains("`g-23`"), "{refusal}");
    assert!(refusal.contains("group add"), "{refusal}");
    assert!(!home.join("formation.sqlite3").exists());
    bare_group::open(&home, "g-23");

    // 1. A join returns group and seat IDs with generation and NO seat_dir.
    let first = ok(&run(Some("sess-1"), &["join", "chief", "--group", "g-23"]));
    assert_eq!(first["group"], "g-23");
    assert_eq!(first["seat"], "chief");
    assert_eq!(first["generation"], 1);
    assert_eq!(first["rebound"], false);
    assert_eq!(first["replaced_session"], Value::Null);
    assert!(first.get("seat_dir").is_none(), "{first}");
    assert!(home.join("formation.sqlite3").is_file());
    assert!(!home.join("sessions").exists());
    assert!(!home.join("rooms").exists());
    assert!(!home.join("groups").exists());

    // 2. Human terminal output omits `Seat folder:` and names the group and seat.
    let mut human_cmd = formation_with_home(&root, &home);
    human_cmd
        .env("CODEX_THREAD_ID", "sess-2")
        .args(["mail", "join", "chief", "--group", "g-23"]);
    let rebound_human = support::on_terminal(human_cmd);
    assert!(rebound_human.status.success(), "{}", rebound_human.stderr);
    assert_eq!(
        rebound_human.stdout,
        "Rebound seat chief in group g-23 (replaced session sess-1). No Scribe link.\n"
    );
    assert!(!rebound_human.stdout.contains("Seat folder:"));

    // 3. A bound session is refused an unknown group, which stays absent, and a second open group,
    // where it gains no seat.
    let g24 = GroupId::try_new("g-24").unwrap();
    let absent = run(Some("sess-2"), &["join", "captain", "--group", "g-24"]);
    expect_refusal(&absent, "group_not_found", None);
    let snap = HomeStore::open(&home).unwrap().read().unwrap();
    assert_eq!(snap.groups().get(&g24).unwrap(), None);
    drop(snap);
    bare_group::open(&home, "g-24");
    let cross = run(Some("sess-2"), &["join", "captain", "--group", "g-24"]);
    expect_refusal(&cross, "cross_group_conflict", None);
    let wrong_group = run(Some("sess-2"), &["inbox", "--group", "g-24"]);
    expect_refusal(
        &wrong_group,
        "unauthorized_session",
        Some("session is bound to group `g-23`"),
    );
    let snap = HomeStore::open(&home).unwrap().read().unwrap();
    assert!(snap.group(&g24).unwrap().seats().list().unwrap().is_empty());
    drop(snap);

    // 4. Concurrent joins on the same seat serialize atomically with zero session files.
    let mut c1_cmd = formation_with_home(&root, &home);
    c1_cmd
        .env("CODEX_THREAD_ID", "race-1")
        .args(["mail", "join", "racer", "--group", "g-23"]);
    let mut c2_cmd = formation_with_home(&root, &home);
    c2_cmd
        .env("CODEX_THREAD_ID", "race-2")
        .args(["mail", "join", "racer", "--group", "g-23"]);
    let c1 = SpawnedChild::spawn(&mut c1_cmd);
    let c2 = SpawnedChild::spawn(&mut c2_cmd);
    let r1 = ok(&c1.wait_within(Duration::from_secs(10)));
    let r2 = ok(&c2.wait_within(Duration::from_secs(10)));
    let mut gens = [
        r1["generation"].as_u64().unwrap(),
        r2["generation"].as_u64().unwrap(),
    ];
    gens.sort_unstable();
    assert_eq!(gens, [1, 2]);
    assert!(r1.get("seat_dir").is_none());
    assert!(r2.get("seat_dir").is_none());
    assert!(!home.join("sessions").exists());
    assert!(!home.join("rooms").exists());

    let snap = HomeStore::open(&home).unwrap().read().unwrap();
    let g23 = GroupId::try_new("g-23").unwrap();
    let racer = snap
        .group(&g23)
        .unwrap()
        .seats()
        .get("racer")
        .unwrap()
        .unwrap();
    assert_eq!(racer.generation, 2);
    let winner = racer.session_id.unwrap();
    assert!(
        snap.verify_session_route(&g23, "racer", 2, &winner)
            .unwrap()
    );
    let loser = if winner.as_str() == "race-1" {
        SessionId::try_new("race-2").unwrap()
    } else {
        SessionId::try_new("race-1").unwrap()
    };
    assert_eq!(snap.session_route(&loser).unwrap(), None);
    drop(snap);
}

#[test]
fn named_join_warns_only_when_no_host_session_is_bound() {
    let group = Group::new();

    // Sessionless named join in JSON mode preserves clean stdout JSON and silent stderr.
    let no_session_json = group.run("captain", &["join", "captain", "--json"]);
    assert!(no_session_json.status.success(), "{no_session_json:?}");
    let doc: Value = serde_json::from_slice(&no_session_json.stdout).unwrap();
    assert_eq!(doc["group"], "trial");
    assert_eq!(doc["seat"], "captain");
    assert_eq!(doc["generation"], 1);
    assert_eq!(doc["rebound"], false);
    assert_eq!(doc["replaced_session"], Value::Null);
    assert_eq!(doc["scribe"], "not_linked");
    assert!(
        no_session_json.stderr.is_empty(),
        "JSON mode should keep stderr quiet: {:?}",
        text(&no_session_json.stderr)
    );

    // Sessionless named join in human mode: human line on stdout, one-line notice on stderr.
    let mut human_cmd = group.command("scout");
    human_cmd
        .env("FORMATION_FORMAT", "human")
        .args(["join", "scout"]);
    let no_session_human = human_cmd.output().unwrap();
    assert!(no_session_human.status.success(), "{no_session_human:?}");
    assert_eq!(
        text(&no_session_human.stdout),
        "Joined group trial as scout. No Scribe link.\n"
    );
    let human_err = text(&no_session_human.stderr);
    assert_eq!(human_err.lines().count(), 1, "{human_err:?}");
    assert!(
        human_err.contains("joined without a host session")
            && human_err.contains("formation mail inbox"),
        "{human_err:?}"
    );

    // Named join WITH a host session (human & JSON, for each supported host env var):
    // no warning on stderr, and existing bindings are preserved/rebound normally.
    for (env_var, session_id) in [
        ("CLAUDE_CODE_SESSION_ID", "claude-sess-1"),
        ("CODEX_THREAD_ID", "codex-sess-1"),
        ("ANTIGRAVITY_CONVERSATION_ID", "agy-sess-1"),
    ] {
        let mut human = group.command("captain");
        human
            .env("FORMATION_FORMAT", "human")
            .env(env_var, session_id)
            .args(["join", "captain"]);
        let human_out = human.output().unwrap();
        assert!(human_out.status.success(), "{env_var}: {human_out:?}");
        assert!(
            human_out.stderr.is_empty(),
            "{env_var}: expected empty stderr in human mode, got {:?}",
            text(&human_out.stderr)
        );

        let mut json_cmd = group.command("captain");
        json_cmd
            .env(env_var, session_id)
            .args(["join", "captain", "--json"]);
        let out = json_cmd.output().unwrap();
        assert!(out.status.success(), "{env_var}: {out:?}");
        assert!(
            out.stderr.is_empty(),
            "{env_var}: expected empty stderr in JSON mode, got {:?}",
            text(&out.stderr)
        );
        let rebound: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(rebound["seat"], "captain");
        assert!(rebound["generation"].as_u64().unwrap() >= 2, "{rebound}");
    }
}
