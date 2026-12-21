//! Local-room contracts through independent CLI processes.
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[cfg(unix)]
#[path = "support/bare_group.rs"]
mod bare_group;
#[cfg(unix)]
mod support;

use cw_testkit::TempRoot;
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use support::SpawnedChild;

/// A commit that seats `loser` fails: a deferred foreign key is checked at COMMIT, after the
/// join has written its session pointer.
#[cfg(unix)]
const FAIL_LOSER_COMMIT: &str = "\
    CREATE TABLE parent(id INTEGER PRIMARY KEY);
    CREATE TABLE child(parent INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);
    CREATE TRIGGER fail_loser AFTER INSERT ON seats WHEN NEW.name = 'loser'
    BEGIN INSERT INTO child VALUES(1); END;";

/// Hold a room's write lock, create the second path once it is held, and let go when the third
/// path appears.
#[cfg(unix)]
const HOLD_WRITE_LOCK: &str = "\
import os, sqlite3, sys, time
db = sqlite3.connect(sys.argv[1], isolation_level=None)
db.execute('BEGIN IMMEDIATE')
open(sys.argv[2], 'w').close()
deadline = time.monotonic() + 30
while not os.path.exists(sys.argv[3]) and time.monotonic() < deadline:
    time.sleep(0.01)
db.execute('ROLLBACK')
";

/// ESC with CSI, OSC closed by BEL, a lone CR, DEL and U+009B, in one line, then a second line.
const CONTROL_BODY: &str = "a\u{1b}[31mred\u{1b}]0;title\u{7}b\rc\u{7f}d\u{9b}2Je\nsecond line";

/// The same first line as a person reads it, every control written out.
const CONTROL_SHOWN: &str = "a\\u{1b}[31mred\\u{1b}]0;title\\u{7}b\\rc\\u{7f}d\\u{9b}2Je";

struct Room(TempRoot);

impl Room {
    fn new() -> Self {
        Self(TempRoot::new("FORMATION").unwrap())
    }

    fn command(&self, seat: &str) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.arg("mail")
            .arg("--room")
            .arg(self.0.path())
            .arg("--as")
            .arg(seat);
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

/// One room in a disposable home, driven from provider sessions or by explicit seat.
struct Home {
    root: TempRoot,
    home: std::path::PathBuf,
}

impl Home {
    fn new() -> Self {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("formation-home");
        let fixture = Self { root, home };
        ok(&fixture.join(None, "probe"));
        fixture
    }

    fn room(&self) -> std::path::PathBuf {
        self.home.join("rooms/trial")
    }

    fn seat_dir(&self, seat: &str) -> std::path::PathBuf {
        self.room().join("seats").join(seat)
    }

    fn pointer(&self, session: &str) -> std::path::PathBuf {
        self.home.join("sessions").join(session)
    }

    /// A `mail` command from `session` with the room only for joins.
    fn command(&self, session: Option<&str>, args: &[&str]) -> Command {
        let mut cmd = formation_with_home(&self.root, &self.home);
        cmd.env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env_remove("FORMATION_ROOM");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd.arg("mail").args(args);
        cmd
    }

    fn mail(&self, session: Option<&str>, args: &[&str]) -> Output {
        self.command(session, args).output().unwrap()
    }

    fn join(&self, session: Option<&str>, seat: &str) -> Output {
        self.mail(session, &["join", seat, "--room", "trial"])
    }

    fn who(&self) -> Vec<String> {
        let out = self.mail(None, &["--room", "trial", "--as", "probe", "who"]);
        let body: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        body["seats"]
            .as_array()
            .map(|seats| {
                seats
                    .iter()
                    .map(|seat| seat["name"].as_str().unwrap().to_owned())
                    .filter(|name| name != "probe" && name != "admiral")
                    .collect()
            })
            .unwrap_or_default()
    }

    fn pointer_text(&self, session: &str) -> Option<String> {
        std::fs::read_to_string(self.pointer(session)).ok()
    }

    #[cfg(unix)]
    fn sql(&self, room: &str, sql: &str) {
        let out = self
            .root
            .command("python3")
            .args([
                "-c",
                "import sqlite3 as s,sys; s.connect(sys.argv[1]).executescript(sys.argv[2])",
            ])
            .arg(self.home.join("rooms").join(room).join("inbox.sqlite3"))
            .arg(sql)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    /// Run a join while the sessions directory takes no new file, so the pointer write fails.
    /// The session must have joined before: only the pointer write then needs a new file.
    #[cfg(unix)]
    fn join_with_unwritable_pointer(&self, session: &str, seat: &str) -> Output {
        let sessions = self.home.join("sessions");
        set_mode(&sessions, 0o500);
        let probe = std::fs::write(sessions.join("probe"), "");
        let out = self.join(Some(session), seat);
        set_mode(&sessions, 0o700);
        assert!(probe.is_err(), "this test needs an unprivileged user");
        out
    }
}

#[cfg(unix)]
fn python3_in_space(root: &Path) -> std::path::PathBuf {
    python3_in_space_from(root, &support::process_guard::python3())
}

#[cfg(unix)]
fn python3_in_space_from(root: &Path, source: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::symlink;

    let python_dir = root.join("python bin with space");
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
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    room.ok("captain", &["join", "captain"]);
    let names: Vec<Value> = room.ok("chief", &["who"])["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| seat["name"].clone())
        .collect();
    assert_eq!(names, ["admiral", "captain", "chief"]);
    let send = ["send", "captain", "--id", "alert-1", "--body", "a probe"];
    let receipt = room.ok("chief", &send);
    assert_eq!(room.ok("chief", &send), receipt);
    assert!(
        !room
            .run(
                "chief",
                &["send", "captain", "--id", "alert-1", "--body", "different"]
            )
            .status
            .success()
    );
    assert!(
        !room
            .run(
                "chief",
                &["send", "missing", "--id", "absent", "--body", "hello"]
            )
            .status
            .success()
    );
    let id = receipt["receipt"].to_string();
    assert!(!room.run("chief", &["ack", &id]).status.success());
    let read = room.ok("captain", &["inbox"]);
    assert_eq!(read["messages"][0]["body"], "a probe");
    assert_eq!(read, room.ok("captain", &["inbox"]));
    room.ok("captain", &["ack", &id]);
    room.ok("captain", &["ack", &id]);
    assert_eq!(room.ok("chief", &send)["receipt"], receipt["receipt"]);
    assert_eq!(
        room.ok("captain", &["inbox"])["messages"],
        serde_json::json!([])
    );
}

#[test]
fn mail_waits_for_an_absent_seat_and_reports_whether_it_is_held() {
    use std::process::Stdio;
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    room.ok("captain", &["join", "captain"]);

    let absent = room.ok(
        "chief",
        &["send", "captain", "--id", "m-1", "--body", "while away"],
    );
    assert_eq!(absent["held"], false);
    let inbox = room.ok("captain", &["inbox"]);
    assert_eq!(inbox["messages"][0]["body"], "while away");
    let sent = inbox["messages"][0]["sent"].as_str().unwrap();
    assert!(is_rfc3339_utc(sent), "sent is not RFC 3339 UTC: {sent}");
    room.ok("captain", &["ack", &absent["receipt"].to_string()]);

    let waiter = room
        .command("captain")
        .args(["inbox", "--wait", "10"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    while !held(&room.ok("chief", &["who"]), "captain") {
        assert!(start.elapsed().as_secs() < 8, "waiter never held its seat");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let waiting = room.ok(
        "chief",
        &["send", "captain", "--id", "m-2", "--body", "while waiting"],
    );
    assert_eq!(waiting["held"], true);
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
        assert_eq!(seat.as_object().unwrap().len(), 5);
    }
    assert_admiral_row(&seats[0]);
    assert_eq!(seats[1]["name"], "captain");
    assert_eq!(seats[1]["undelivered"], 1);
    assert_eq!(seats[1]["unacknowledged"], 1);
    assert_eq!(seats[1]["held"], false);
    assert_eq!(seats[1]["seen"], Value::Null);
    assert_eq!(seats[2]["name"], "chief");
    assert_eq!(seats[2]["undelivered"], 0);
    assert_eq!(seats[2]["unacknowledged"], 0);
    assert_eq!(seats[2]["held"], true);
    assert!(is_rfc3339_utc(seats[2]["seen"].as_str().unwrap()));
}

/// The admiral's seat is in every room, with counts and no presence.
fn assert_admiral_row(seat: &Value) {
    assert_eq!(seat["name"], "admiral");
    assert_eq!(seat["undelivered"], 0);
    assert_eq!(seat["unacknowledged"], 0);
    assert_eq!(seat["held"], Value::Null);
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
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    room.ok("captain", &["join", "captain"]);
    let out = room.run(
        "chief",
        &["send", "ghost", "--id", "g-1", "--body", "anyone there"],
    );
    expect_refusal(&out, "unknown_recipient", Some("captain, chief"));
}

#[test]
fn who_lists_every_joined_seat_with_undelivered_unacknowledged_held_and_seen() {
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    room.ok("captain", &["join", "captain"]);
    room.ok(
        "chief",
        &["send", "captain", "--id", "w-1", "--body", "pending"],
    );

    let who = room.ok("chief", &["who"]);
    let seats = who["seats"].as_array().unwrap();
    assert_eq!(seats.len(), 3);
    assert_admiral_row(&seats[0]);
    assert_eq!(seats[1]["name"], "captain");
    assert_eq!(seats[1]["undelivered"], 1);
    assert_eq!(seats[1]["unacknowledged"], 1);
    assert!(seats[1].get("unread").is_none());
    assert_eq!(seats[1]["held"], false);
    assert_eq!(seats[1]["seen"], Value::Null);
    assert_eq!(seats[2]["name"], "chief");
    assert_eq!(seats[2]["undelivered"], 0);
    assert_eq!(seats[2]["unacknowledged"], 0);
    assert_eq!(seats[2]["held"], true);
    assert!(is_rfc3339_utc(seats[2]["seen"].as_str().unwrap()));
}

#[test]
fn concurrent_duplicate_sends_wake_a_waiter_once() {
    use std::process::Stdio;
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    room.ok("captain", &["join", "captain"]);
    let sentry = room
        .command("captain")
        .args(["inbox", "--wait", "5"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut sends = Vec::new();
    for _ in 0..4 {
        sends.push(
            room.command("chief")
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
fn named_room_mail_flow_works_with_as_and_no_key_file() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    let joined_chief = run_ok(
        formation_with_home(&root, &home).args(["mail", "join", "chief", "--room", "trial"]),
    );
    assert_eq!(joined_chief["seat"], "chief");
    assert_eq!(joined_chief["rebound"], false);

    run_ok(formation_with_home(&root, &home).args(["mail", "join", "captain", "--room", "trial"]));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let room_dir = home.join("rooms").join("trial");
        let dir_mode = std::fs::metadata(&room_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let db_mode = std::fs::metadata(room_dir.join("inbox.sqlite3"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(db_mode, 0o600);
    }

    let sent = run_ok(formation_with_home(&root, &home).args([
        "mail", "send", "captain", "--id", "check-1", "--body", "ready", "--room", "trial", "--as",
        "chief",
    ]));
    let receipt = sent["receipt"].to_string();

    let inbox = run_ok(
        formation_with_home(&root, &home)
            .args(["mail", "inbox", "--room", "trial", "--as", "captain"]),
    );
    assert_eq!(inbox["messages"][0]["sender"], "chief");
    assert_eq!(inbox["messages"][0]["body"], "ready");

    let ack = run_ok(formation_with_home(&root, &home).args([
        "mail", "ack", &receipt, "--room", "trial", "--as", "captain",
    ]));
    assert_eq!(ack["acknowledged"], sent["receipt"]);
}

#[test]
fn session_env_resolves_room_and_seat_without_flags() {
    for env_var in [
        "CLAUDE_CODE_SESSION_ID",
        "CODEX_THREAD_ID",
        "ANTIGRAVITY_CONVERSATION_ID",
    ] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("formation-home");

        run_ok(
            formation_with_home(&root, &home)
                .env(env_var, "session-chief-1")
                .args(["mail", "join", "chief", "--room", "trial"]),
        );
        run_ok(
            formation_with_home(&root, &home)
                .env(env_var, "session-captain-1")
                .args(["mail", "join", "captain", "--room", "trial"]),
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
    let chief = "agy-chief-1";
    let captain = "agy-captain-1";

    run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", chief)
            .args(["mail", "join", "chief", "--room", "trial"]),
    );
    run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain)
            .args(["mail", "join", "captain", "--room", "trial"]),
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
        .filter(|name| *name != "admiral")
        .collect();
    assert_eq!(names, ["captain", "chief"]);

    let watches = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain)
            .args(["watch", "list", "--json"]),
    );
    assert_eq!(watches["watches"].as_array().unwrap().len(), 0);

    apply_roster(&root, &home);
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

    let overridden = run_ok(
        session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", captain)
            .args(["mail", "inbox", "--as", "chief"]),
    );
    assert!(overridden["messages"].as_array().unwrap().is_empty());

    for (winner_var, winner, loser) in [
        ("CLAUDE_CODE_SESSION_ID", "claude-wins", "agy-loses-claude"),
        ("CODEX_THREAD_ID", "codex-wins", "agy-loses-codex"),
    ] {
        let mut join = session_cmd(&root, &home, winner_var, winner);
        join.env("ANTIGRAVITY_CONVERSATION_ID", loser)
            .args(["mail", "join", "chief", "--room", "trial"]);
        assert_eq!(run_ok(&mut join)["seat"], "chief");
        assert!(home.join("sessions").join(winner).is_file());
        assert!(!home.join("sessions").join(loser).exists());

        let winner_inbox =
            run_ok(session_cmd(&root, &home, winner_var, winner).args(["mail", "inbox"]));
        assert!(winner_inbox["messages"].as_array().unwrap().is_empty());
        let mut lost = session_cmd(&root, &home, "ANTIGRAVITY_CONVERSATION_ID", loser);
        lost.args(["mail", "inbox", "--room", "trial"]);
        expect_refusal(&lost.output().unwrap(), "seat_required", Some("--as"));
    }
}

fn session_cmd(root: &TempRoot, home: &Path, var: &str, id: &str) -> Command {
    let mut cmd = formation_with_home(root, home);
    cmd.env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("FORMATION_ROOM")
        .env(var, id);
    cmd
}

fn apply_roster(root: &TempRoot, home: &Path) {
    let roster = concat!(
        r#"{"version":2,"seats":["#,
        r#"{"name":"chief","role":"chief","host":"claude-desktop"},"#,
        r#"{"name":"captain","role":"captain","host":"claude-desktop","#,
        r#""workspace":"app","reports_to":"chief"}],"routes":[]}"#,
    );
    let mut child = formation_with_home(root, home)
        .args(["roster", "apply", "--room", "trial"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(roster.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn missing_room_or_seat_or_unknown_room_refuses_without_creating_files() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    let no_room = formation_with_home(&root, &home)
        .args(["mail", "inbox"])
        .output()
        .unwrap();
    expect_refusal(&no_room, "room_required", Some("--room"));
    assert!(!home.exists());

    let missing_room = formation_with_home(&root, &home)
        .args(["mail", "inbox", "--room", "ghost"])
        .output()
        .unwrap();
    expect_refusal(&missing_room, "room_not_found", None);
    assert!(!home.exists());

    run_ok(formation_with_home(&root, &home).args(["mail", "join", "chief", "--room", "trial"]));
    let room_dir = home.join("rooms").join("trial");
    let mut before: Vec<_> = std::fs::read_dir(&room_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    before.sort();

    let no_seat = formation_with_home(&root, &home)
        .args(["mail", "inbox", "--room", "trial"])
        .output()
        .unwrap();
    expect_refusal(&no_seat, "seat_required", Some("--as"));

    let mut after: Vec<_> = std::fs::read_dir(&room_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    after.sort();
    assert_eq!(before, after);
    assert!(!home.join("sessions").exists());
}

#[test]
fn second_session_rebinds_taken_seat_and_evicts_first() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    let first = run_ok(
        formation_with_home(&root, &home)
            .env("CLAUDE_CODE_SESSION_ID", "sess-first")
            .args(["mail", "join", "chief", "--room", "trial"]),
    );
    assert_eq!(first["rebound"], false);
    assert_eq!(first["replaced_session"], Value::Null);

    let second = run_ok(
        formation_with_home(&root, &home)
            .env("CLAUDE_CODE_SESSION_ID", "sess-second")
            .args(["mail", "join", "chief", "--room", "trial"]),
    );
    assert_eq!(second["seat"], "chief");
    assert_eq!(second["rebound"], true);
    assert_eq!(second["replaced_session"], "sess-first");

    let evicted = formation_with_home(&root, &home)
        .env("CLAUDE_CODE_SESSION_ID", "sess-first")
        .args(["mail", "inbox"])
        .output()
        .unwrap();
    expect_refusal(&evicted, "seat_required", Some("--as"));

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

    let home = root.path().join("home");
    let bin = root.path().join("scribe-bin");
    std::fs::create_dir(&bin).unwrap();
    let scribe = bin.join("scribe");
    support::process_guard::write_python_fixture(
        &scribe,
        r#"import json, os
assert os.environ['PATH'] == os.environ['EXPECTED_PATH']
print(json.dumps({'items': [{'id': 'trial', 'closed': None, 'seats': [
    {'name': 'captain', 'transcripts': ['session-one']}
]}]}))
"#,
    );
    assert!(!bin.join("python3").exists());

    let child = SpawnedChild::spawn(
        formation_with_home(&root, &home)
            .env("PATH", &bin)
            .env("EXPECTED_PATH", &bin)
            .env(support::process_guard::PYTHON3_ENV, &python)
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]),
    );
    let joined = child.wait_within(Duration::from_secs(10));
    assert_eq!(ok(&joined)["seat"], "captain");
}

#[cfg(unix)]
#[test]
fn join_resolves_scribe_seats_and_refuses_missing_or_ambiguous_results() {
    use std::os::unix::fs::PermissionsExt;
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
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
        cmd
    };
    fixture(
        r#"{"items":[{"id":"closed","closed":"yesterday","seats":[{"name":"old","transcripts":["session-one"]}]},{"id":"shift","closed":null,"seats":[{"name":"captain","transcripts":["session-one"]}]}]}"#,
    );
    assert_eq!(run_ok(&mut join())["seat"], "captain");
    assert!(home.join("rooms/shift/inbox.sqlite3").exists());
    fixture(
        r#"{"items":[{"id":"closed","closed":"yesterday","seats":[{"name":"old","transcripts":["session-one"]}]}]}"#,
    );
    expect_refusal(
        &join().output().unwrap(),
        "no_scribe_seat",
        Some("join the scribe group"),
    );
    fixture(
        r#"{"items":[{"id":"one","closed":null,"seats":[{"name":"chief","transcripts":["session-one"]}]},{"id":"two","closed":null,"seats":[{"name":"captain","transcripts":["session-one"]}]}]}"#,
    );
    let ambiguous = join().output().unwrap();
    expect_refusal(&ambiguous, "ambiguous_scribe_seat", Some("one/chief"));
    expect_refusal(&ambiguous, "ambiguous_scribe_seat", Some("two/captain"));
    std::fs::write(&scribe, "#!/bin/sh\nprintf 'failed\\nmore' >&2\nexit 1\n").unwrap();
    let failed = join().output().unwrap();
    expect_refusal(
        &failed,
        "scribe_unavailable",
        Some("formation mail join <seat> --room <room>"),
    );
    let message = refusal_message(&failed, "scribe_unavailable");
    assert!(message.contains("failed"), "{message}");
    fixture("not json");
    expect_refusal(&join().output().unwrap(), "scribe_unavailable", None);
    std::fs::remove_file(&scribe).unwrap();
    let missing = join().output().unwrap();
    expect_refusal(
        &missing,
        "scribe_unavailable",
        Some("formation mail join <seat> --room <room>"),
    );
    let message = refusal_message(&missing, "scribe_unavailable");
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
                .args(["mail", "join", "captain", "--room", "trial"])
        )["seat"],
        "captain"
    );
}

#[cfg(unix)]
#[test]
fn interrupted_scribe_lookup_reaps_the_group_without_joining() {
    for signal in [libc::SIGINT, libc::SIGTERM] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("home");
        let bin = root.path().join("scribe-bin");
        let ready = root.path().join("ready");
        let stopped = root.path().join("stopped");
        let python = python3_in_space(root.path());
        std::fs::create_dir(&bin).unwrap();
        let scribe = bin.join("scribe");
        support::process_guard::write_python_fixture(
            &scribe,
            r#"import os, signal
ready, stopped = os.environ['READY'], os.environ['STOPPED']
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
                .env(support::process_guard::PYTHON3_ENV, &python)
                .env("READY", &ready)
                .env("STOPPED", &stopped)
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
        assert!(!home.join("rooms").exists());
        assert!(!home.join("sessions").exists());
    }
}

#[cfg(unix)]
#[test]
fn scribe_capture_refuses_overflow_and_sweeps_pipe_holders() {
    use support::process_guard::ProcessGuard;
    const DEADLINE: Duration = Duration::from_secs(5);
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("home");
    let bin = root.path().join("scribe-bin");
    let python = python3_in_space(root.path());
    std::fs::create_dir(&bin).unwrap();
    let scribe = bin.join("scribe");
    assert!(!bin.join("python3").exists());
    // Every fixture bounds its own life, so a regression cannot leave it running.
    let fixture = |body: &str| {
        support::process_guard::write_python_fixture(
            &scribe,
            &format!(
                "import os, signal\nsignal.alarm(10)\n{}\n{body}\n",
                support::process_guard::RECORD_IDENTITY_PY
            ),
        );
    };
    let join = |pids: &Path| {
        let mut cmd = formation_with_home(&root, &home);
        cmd.env("PATH", &bin)
            .env(support::process_guard::PYTHON3_ENV, &python)
            .env("PIDFILE", pids)
            .env("CLAUDE_CODE_SESSION_ID", "session-one")
            .args(["mail", "join"]);
        cmd
    };
    for (stream, size) in [("stdout", 4 * 1024 * 1024 + 1), ("stderr", 64 * 1024 + 1)] {
        let writer = ProcessGuard::new(root.path().join(format!("{stream}.pid")));
        fixture(&format!(
            "import sys\n\
             record_identity(os.environ['PIDFILE'])\n\
             sys.{stream}.buffer.write(b'x' * {size})"
        ));
        let out = SpawnedChild::spawn(&mut join(writer.path())).wait_within(DEADLINE);
        assert!(writer.pid().is_some(), "the fixture never started");
        expect_refusal(&out, "scribe_unavailable", Some("exceeded"));
        assert!(!home.join("rooms").exists());
        assert!(!home.join("sessions").exists());
    }
    // The leader waits until its child holds both inherited streams before exiting.
    // Successful JSON collection requires the supervisor to close those streams first.
    // The holder records its PID and ends on its own alarm. When supervision regresses, the
    // deadline fails the test and the alarm ends the holder.
    let holder = ProcessGuard::new(root.path().join("holder.pid"));
    fixture(
        r#"import select, sys
r, w = os.pipe()
if os.fork() == 0:
    os.close(r)
    record_identity(os.environ['PIDFILE'])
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
    let out = SpawnedChild::spawn(&mut join(holder.path())).wait_within(DEADLINE);
    assert_eq!(ok(&out)["seat"], "captain");
    assert!(holder.pid().is_some(), "the pipe holder never started");
    // The holder may linger as a zombie until its adoptive parent waits; only a running holder
    // outlives the join.
    assert!(
        holder.exited_within(Duration::from_secs(2)),
        "the pipe holder outlived the join: {:?}",
        holder.state()
    );
    assert!(home.join("rooms/shift/inbox.sqlite3").exists());
}

#[cfg(unix)]
#[test]
fn inbox_streams_a_reply_larger_than_a_pipe_and_keeps_refusal_exit_codes() {
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    room.ok("captain", &["join", "captain"]);
    // Twelve bodies at the 8192-byte limit: the inbox reply is well over a 64 KiB pipe buffer.
    let body = "x".repeat(8000);
    for id in 1..=12 {
        room.ok(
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
    let out = SpawnedChild::spawn(room.command("captain").arg("inbox"))
        .wait_within(Duration::from_secs(10));
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.len() > 64 * 1024, "reply fits one pipe buffer");
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["messages"].as_array().unwrap().len(), 12);

    let refused = SpawnedChild::spawn(room.command("nobody").arg("inbox"))
        .wait_within(Duration::from_secs(10));
    expect_refusal(&refused, "unknown_seat", None);
}

#[cfg(unix)]
#[test]
fn mail_log_show_and_status_refuse_unjoined_seats_with_join_remedy() {
    let room = Room::new();
    room.ok("alpha", &["join", "alpha"]);

    let remedy = "seat has not joined this room; run `formation mail join` first";
    for args in [&["log", "--json"][..], &["show", "1", "--json"]] {
        let refused = room.run("ghost", args);
        expect_refusal(&refused, "unknown_seat", Some(remedy));
        let body: Value = serde_json::from_slice(&refused.stderr).unwrap();
        assert_eq!(body["error"], remedy, "{args:?}");
    }

    let mut status = room.0.command(env!("CARGO_BIN_EXE_formation"));
    status
        .args(["status", "--room"])
        .arg(room.0.path())
        .args(["--as", "ghost", "--json"]);
    let refused = SpawnedChild::spawn(&mut status).wait_within(Duration::from_secs(10));
    expect_refusal(&refused, "unknown_seat", Some(remedy));
    let body: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(body["error"], remedy, "status");
}

#[cfg(unix)]
#[test]
fn a_waiting_inbox_read_is_cut_off_at_the_caller_deadline_and_reaped() {
    let room = Room::new();
    room.ok("captain", &["join", "captain"]);
    // An empty inbox read waits up to 30 seconds for mail; the caller's deadline is far shorter.
    let reader = SpawnedChild::spawn(room.command("captain").args(["inbox", "--wait", "30"]));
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
    let home = root.path().join("home");
    let bin = root.path().join("scribe-bin");
    // An absolute interpreter, so a current-directory `python3` still runs under the fixture PATH.
    let python = python3_in_space(root.path());
    std::fs::create_dir(&bin).unwrap();
    assert!(!bin.join("python3").exists());
    let guard = ProcessGuard::new(root.path().join("recorded.pid"));
    // Refuse /proc, as a host without it does, so the recorder falls back to `ps`.
    support::process_guard::write_python_fixture(
        &bin.join("scribe"),
        &format!(
            "import builtins, os, signal, sys\nsignal.alarm(10)\n{}\n\
             real_open = builtins.open\n\
             def refuse_proc(path, *args, **kwargs):\n\
            \x20   if str(path).startswith('/proc/'):\n\
            \x20       raise FileNotFoundError(path)\n\
            \x20   return real_open(path, *args, **kwargs)\n\
             builtins.open = refuse_proc\n\
             record_identity(os.environ['PIDFILE'])\n\
             sys.stdout.write('{{\"items\":[{{\"id\":\"shift\",\"closed\":null,'\n\
                              '\"seats\":[{{\"name\":\"captain\",'\n\
                              '\"transcripts\":[\"session-one\"]}}]}}]}}')\n",
            support::process_guard::RECORD_IDENTITY_PY
        ),
    );
    let out = SpawnedChild::spawn(
        formation_with_home(&root, &home)
            .env("PATH", &bin)
            .env(support::process_guard::PYTHON3_ENV, &python)
            .env("PIDFILE", guard.path())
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

#[test]
fn join_creates_the_seat_folder_and_reports_it_again_on_rejoin() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let join = || {
        run_ok(
            formation_with_home(&root, &home)
                .env("CLAUDE_CODE_SESSION_ID", "sess-folder")
                .args(["mail", "join", "chief", "--room", "trial"]),
        )
    };

    let first = join();
    let expected = home.join("rooms/trial/seats/chief");
    assert_eq!(first["seat_dir"], expected.to_str().unwrap());
    assert_eq!(first["seat"], "chief");
    assert_eq!(first["rebound"], false);
    assert_eq!(first["replaced_session"], Value::Null);
    assert!(expected.is_dir());

    std::fs::write(expected.join("held"), "kept").unwrap();
    let second = join();
    assert_eq!(second["seat_dir"], first["seat_dir"]);
    assert_eq!(
        std::fs::read_to_string(expected.join("held")).unwrap(),
        "kept"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&expected).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "seat folder mode {mode:o}");
    }
}

#[test]
fn seat_folder_follows_a_room_path() {
    let room = Room::new();
    let joined = room.ok("chief", &["join", "chief"]);
    let expected = room.0.path().join("seats/chief");
    assert_eq!(joined["seat_dir"], expected.to_str().unwrap());
    assert!(expected.is_dir());
}

#[test]
fn join_fails_when_the_seat_folder_cannot_be_created() {
    let room = Room::new();
    std::fs::create_dir_all(room.0.path()).unwrap();
    let blocker = room.0.path().join("seats");
    std::fs::write(&blocker, "not a directory").unwrap();
    let out = room.run("chief", &["join", "chief"]);
    expect_refusal(
        &out,
        "seat_dir_unavailable",
        Some(blocker.to_str().unwrap()),
    );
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

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[cfg(unix)]
fn legacy_seat_dir(home: &Home, seat: &str) -> std::path::PathBuf {
    let dir = home.seat_dir(seat);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("held"), "kept").unwrap();
    set_mode(&dir, 0o755);
    dir
}

#[cfg(unix)]
#[test]
fn legacy_seat_folder_refuses_with_the_fix_and_joins_once_corrected() {
    let home = Home::new();
    ok(&home.join(Some("seed"), "seed"));
    let dir = legacy_seat_dir(&home, "legacy");

    let message = refusal_message(
        &home.join(Some("sess-legacy"), "legacy"),
        "seat_dir_unavailable",
    );
    assert!(message.contains(dir.to_str().unwrap()), "{message}");
    assert!(message.contains("0755"), "{message}");
    assert!(message.contains("0700"), "{message}");
    assert!(message.contains("chmod -- 700"), "{message}");
    assert!(message.contains("mail join"), "{message}");
    assert_eq!(home.who(), ["seed"]);
    assert_eq!(home.pointer_text("sess-legacy"), None);
    assert_eq!(mode_of(&dir), 0o755);
    assert_eq!(std::fs::read_to_string(dir.join("held")).unwrap(), "kept");

    set_mode(&dir, 0o700);
    let joined = ok(&home.join(Some("sess-legacy"), "legacy"));
    assert_eq!(joined["seat_dir"], dir.to_str().unwrap());
    assert_eq!(home.who(), ["legacy", "seed"]);
    assert_eq!(home.pointer_text("sess-legacy").as_deref(), Some("trial\n"));
    assert_eq!(std::fs::read_to_string(dir.join("held")).unwrap(), "kept");
}

#[cfg(unix)]
#[test]
fn unsafe_seat_folders_stay_refused() {
    use std::os::unix::fs::symlink;
    let home = Home::new();
    ok(&home.join(Some("seed"), "seed"));
    let target = home.root.path().join("elsewhere");
    std::fs::create_dir(&target).unwrap();
    set_mode(&target, 0o700);
    symlink(&target, home.seat_dir("linked")).unwrap();
    let message = refusal_message(
        &home.join(Some("sess-link"), "linked"),
        "seat_dir_unavailable",
    );
    assert!(message.contains("seat folder"), "{message}");
    assert_eq!(home.who(), ["seed"]);
    assert_eq!(home.pointer_text("sess-link"), None);

    let group = home.seat_dir("group");
    std::fs::create_dir_all(&group).unwrap();
    set_mode(&group, 0o770);
    refusal_message(
        &home.join(Some("sess-group"), "group"),
        "seat_dir_unavailable",
    );
    assert_eq!(mode_of(&group), 0o770);
    assert_eq!(home.who(), ["seed"]);
}

#[cfg(unix)]
#[test]
fn failed_pointer_write_leaves_a_new_seat_unjoined_and_retry_succeeds() {
    let home = Home::new();
    ok(&home.join(Some("seed"), "seed"));
    ok(&home.mail(Some("sess-new"), &["join", "away", "--room", "elsewhere"]));

    let out = home.join_with_unwritable_pointer("sess-new", "fresh");
    let message = refusal_message(&out, "mail_file");
    assert!(message.contains("temporary file"), "{message}");
    assert_eq!(home.who(), ["seed"]);
    assert_eq!(
        home.pointer_text("sess-new").as_deref(),
        Some("elsewhere\n")
    );
    let send = home.mail(
        None,
        &[
            "--room", "trial", "--as", "seed", "send", "fresh", "--id", "x", "--body", "hi",
        ],
    );
    expect_refusal(&send, "unknown_recipient", None);

    ok(&home.join(Some("sess-new"), "fresh"));
    assert_eq!(home.who(), ["fresh", "seed"]);
    assert_eq!(home.pointer_text("sess-new").as_deref(), Some("trial\n"));
}

#[cfg(unix)]
#[test]
fn failed_rebind_keeps_the_owner_the_route_and_pending_mail() {
    let home = Home::new();
    ok(&home.join(Some("seed"), "seed"));
    ok(&home.join(Some("sess-old"), "keeper"));
    ok(&home.mail(
        Some("seed"),
        &["send", "keeper", "--id", "m1", "--body", "pending"],
    ));
    ok(&home.mail(Some("sess-new"), &["join", "away", "--room", "elsewhere"]));

    let out = home.join_with_unwritable_pointer("sess-new", "keeper");
    refusal_message(&out, "mail_file");
    assert_eq!(
        home.pointer_text("sess-new").as_deref(),
        Some("elsewhere\n")
    );
    assert_eq!(home.pointer_text("sess-old").as_deref(), Some("trial\n"));
    let inbox = ok(&home.mail(Some("sess-old"), &["inbox"]));
    assert_eq!(inbox["messages"][0]["body"], "pending");
    let intruder = home.mail(Some("sess-new"), &["--room", "trial", "inbox"]);
    expect_refusal(&intruder, "seat_required", None);

    let rebound = ok(&home.join(Some("sess-new"), "keeper"));
    assert_eq!(rebound["replaced_session"], "sess-old");
    assert_eq!(
        ok(&home.mail(Some("sess-new"), &["inbox"]))["messages"][0]["body"],
        "pending"
    );
}

#[cfg(unix)]
#[test]
fn failed_rebind_at_the_seat_folder_keeps_the_prior_owner() {
    let home = Home::new();
    ok(&home.join(Some("seed"), "seed"));
    ok(&home.join(Some("sess-old"), "keeper"));
    let dir = home.seat_dir("keeper");
    set_mode(&dir, 0o755);

    refusal_message(
        &home.join(Some("sess-new"), "keeper"),
        "seat_dir_unavailable",
    );
    assert_eq!(home.pointer_text("sess-new"), None);
    assert_eq!(home.pointer_text("sess-old").as_deref(), Some("trial\n"));
    ok(&home.mail(Some("sess-old"), &["who"]));

    set_mode(&dir, 0o700);
    let rebound = ok(&home.join(Some("sess-new"), "keeper"));
    assert_eq!(rebound["replaced_session"], "sess-old");
}

#[test]
fn headless_join_still_needs_no_route() {
    let home = Home::new();
    let joined = ok(&home.join(None, "headless"));
    assert_eq!(joined["seat"], "headless");
    assert_eq!(home.who(), ["headless"]);
    assert!(!home.home.join("sessions").exists());
}

#[test]
fn unreadable_prior_pointer_refuses_before_anything_changes() {
    let home = Home::new();
    ok(&home.join(Some("seed"), "seed"));
    let blocker = home.pointer("sess-new");
    std::fs::create_dir(&blocker).unwrap();

    refusal_message(&home.join(Some("sess-new"), "fresh"), "mail_file");
    assert_eq!(home.who(), ["seed"]);

    std::fs::remove_dir(&blocker).unwrap();
    ok(&home.join(Some("sess-new"), "fresh"));
    assert_eq!(home.who(), ["fresh", "seed"]);
}

#[cfg(unix)]
#[test]
fn failed_commit_puts_the_route_back() {
    let home = Home::new();
    ok(&home.join(Some("seed"), "seed"));
    home.sql("trial", FAIL_LOSER_COMMIT);

    let first = home.join(Some("sess-new"), "loser");
    refusal_message(&first, "mail_database");
    assert_eq!(home.pointer_text("sess-new"), None);
    assert_eq!(home.who(), ["seed"]);

    ok(&home.mail(Some("sess-new"), &["join", "away", "--room", "elsewhere"]));
    refusal_message(&home.join(Some("sess-new"), "loser"), "mail_database");
    assert_eq!(
        home.pointer_text("sess-new").as_deref(),
        Some("elsewhere\n")
    );
    assert_eq!(home.who(), ["seed"]);

    home.sql("trial", "DROP TRIGGER fail_loser;");
    ok(&home.join(Some("sess-new"), "loser"));
    assert_eq!(home.pointer_text("sess-new").as_deref(), Some("trial\n"));
}

#[cfg(unix)]
#[test]
fn failing_join_cannot_undo_a_concurrent_join_of_the_same_session() {
    let home = Home::new();
    ok(&home.mail(Some("sess"), &["join", "old", "--room", "prior"]));
    ok(&home.mail(None, &["join", "probe", "--room", "contested"]));
    home.sql("contested", FAIL_LOSER_COMMIT);
    let held = home.root.path().join("held");
    let release = home.root.path().join("release");
    let mut blocker = SpawnedChild::spawn(
        home.root
            .command("python3")
            .args(["-c", HOLD_WRITE_LOCK])
            .arg(home.home.join("rooms/contested/inbox.sqlite3"))
            .arg(&held)
            .arg(&release),
    );
    blocker.until(Duration::from_secs(10), || held.exists().then_some(()));

    // The first join owns the session's route and waits for the contested room's write lock.
    let mut first = SpawnedChild::spawn(
        &mut home.command(Some("sess"), &["join", "loser", "--room", "contested"]),
    );
    let lock = home.pointer("sess.lock");
    let owner = format!("{{\"pid\":{},", first.pid());
    first.until(Duration::from_secs(4), || {
        std::fs::read_to_string(&lock)
            .ok()
            .filter(|record| record.starts_with(&owner))
    });
    let mut second =
        SpawnedChild::spawn(&mut home.command(Some("sess"), &["join", "winner", "--room", "wins"]));
    // Fails if the second join runs to completion while the first still owns the route.
    let observed = std::time::Instant::now() + Duration::from_secs(1);
    second.until(Duration::from_secs(2), || {
        (std::time::Instant::now() >= observed).then_some(())
    });
    std::fs::write(&release, "").unwrap();

    let failed = first.wait_within(Duration::from_secs(10));
    let message = refusal_message(&failed, "mail_database");
    assert!(message.contains("commit"), "{message}");
    ok(&second.wait_within(Duration::from_secs(20)));
    assert!(
        blocker
            .wait_within(Duration::from_secs(10))
            .status
            .success()
    );
    assert_eq!(home.pointer_text("sess").as_deref(), Some("wins\n"));
    ok(&home.mail(Some("sess"), &["who"]));
}

#[cfg(unix)]
#[test]
fn startup_route_check_refuses_a_missing_pointer_despite_a_room_override() {
    let home = Home::new();
    ok(&home.join(Some("sess"), "keeper"));
    // The startup procedure's command, in a session that inherited FORMATION_ROOM.
    let check = || {
        home.root
            .command("env")
            .env("FORMATION_HOME", &home.home)
            .env("FORMATION_ROOM", "trial")
            .env("CODEX_THREAD_ID", "sess")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .args(["-u", "FORMATION_ROOM"])
            .arg(env!("CARGO_BIN_EXE_formation"))
            .args(["mail", "who"])
            .output()
            .unwrap()
    };
    let listed = ok(&check());
    assert!(
        listed["seats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|seat| seat["name"] == "keeper"),
        "{listed}"
    );

    std::fs::rename(home.pointer("sess"), home.root.path().join("aside")).unwrap();
    let overridden = home
        .command(Some("sess"), &["who"])
        .env("FORMATION_ROOM", "trial")
        .output()
        .unwrap();
    ok(&overridden);
    expect_refusal(&check(), "room_required", None);
}

/// Run a mail verb with `FORMATION_FORMAT` set and stdout piped.
fn piped_with(room: &Room, seat: &str, format: Option<&str>, args: &[&str]) -> Output {
    let mut cmd = room.command(seat);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    cmd.args(args).output().unwrap()
}

/// Run a mail verb with stdout on a real terminal.
#[cfg(unix)]
fn on_terminal(
    room: &Room,
    seat: &str,
    format: Option<&str>,
    args: &[&str],
) -> support::OnTerminal {
    let mut cmd = room.command(seat);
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
    let room = Room::new();
    let join = on_terminal(&room, "chief", None, &["join", "chief"]);
    assert!(join.status.success(), "{}", join.stderr);
    let seat_dir = room.0.path().join("seats/chief");
    assert_eq!(
        join.stdout,
        format!("Joined as chief\nSeat folder: {}\n", seat_dir.display())
    );
    assert!(join.stderr.is_empty());
    room.ok("captain", &["join", "captain"]);

    let send = on_terminal(
        &room,
        "chief",
        None,
        &["send", "captain", "--id", "t-1", "--body", "first\nsecond"],
    );
    assert_eq!(
        send.stdout,
        "Sent t-1 as receipt 1; recipient is not present\n"
    );

    let who = on_terminal(&room, "chief", None, &["who"]);
    let lines: Vec<&str> = who.stdout.lines().collect();
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        ["SEAT", "HELD", "SEEN", "UNDELIVERED", "UNACKNOWLEDGED"]
    );
    assert_eq!(
        lines[1].split_whitespace().collect::<Vec<_>>(),
        ["admiral", "-", "-", "0", "0"]
    );
    assert_eq!(
        lines[2].split_whitespace().collect::<Vec<_>>(),
        ["captain", "no", "-", "1", "1"]
    );
    let chief = lines[3].split_whitespace().collect::<Vec<_>>();
    assert_eq!(chief[..2], ["chief", "yes"]);
    assert_eq!(chief[3..], ["0", "0"]);
    // The counts sit under the right edge of their headers.
    assert!(lines[0].ends_with("UNACKNOWLEDGED") && lines[1].ends_with("              0"));
    assert!(serde_json::from_str::<Value>(&who.stdout).is_err());

    let inbox = on_terminal(&room, "captain", None, &["inbox"]);
    let header = inbox.stdout.lines().next().unwrap();
    let parts: Vec<&str> = header.split("  ").collect();
    assert_eq!(parts.len(), 5, "{header}");
    assert_eq!(parts[0], "#1");
    assert_eq!(parts[2], "chief → captain");
    assert_eq!(parts[3], "stored");
    assert_eq!(parts[4], "id t-1");
    assert!(inbox.stdout.contains("\n  first\n  second\n"));

    let sent = on_terminal(&room, "chief", None, &["sent"]);
    let header: Vec<&str> = sent
        .stdout
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(header, ["RECEIPT", "TIME", "TO", "STATE", "ID"]);

    let ack = on_terminal(&room, "captain", None, &["ack", "1"]);
    assert_eq!(ack.stdout, "Acknowledged receipt 1\n");

    let empty = on_terminal(&room, "captain", None, &["inbox"]);
    assert!(empty.stdout.is_empty());
    assert_eq!(empty.stderr, "No unacknowledged mail.\n");

    for preference in [None, Some("human"), Some("auto"), Some("unrecognized")] {
        let expected = on_terminal(&room, "chief", preference, &["who"]);
        assert!(expected.stdout.starts_with("SEAT"), "{preference:?}");
    }
    for (preference, args) in [
        (None, &["who", "--json"][..]),
        (Some("human"), &["who", "--json"]),
        (Some("human"), &["--json", "who"]),
        (Some("json"), &["who"]),
        (Some("JSON"), &["who"]),
    ] {
        let json = on_terminal(&room, "chief", preference, args);
        let value: Value = serde_json::from_str(&json.stdout).unwrap();
        assert_eq!(
            value["seats"].as_array().unwrap().len(),
            3,
            "{preference:?}"
        );
    }
    let json_sent = on_terminal(&room, "chief", Some("human"), &["sent", "--json"]);
    let value: Value = serde_json::from_str(&json_sent.stdout).unwrap();
    assert_eq!(value["total"], 1);
    assert_eq!(value["truncated"], false);
}

#[test]
fn human_mail_shows_control_characters_as_escapes_and_json_keeps_them() {
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    room.ok("captain", &["join", "captain"]);
    room.ok(
        "chief",
        &["send", "captain", "--id", "c-1", "--body", CONTROL_BODY],
    );
    room.ok(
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
    room.ok(
        "chief",
        &["send", "captain", "--id", "c-3", "--body", marks],
    );

    for args in [
        &["inbox"][..],
        &["show", "1"],
        &["log", "--full"],
        &["log", "--threads", "--full"],
    ] {
        let out = piped_with(&room, "captain", Some("human"), args);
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
        let json = room.ok("captain", &[verb, "--json"]);
        let sent = json["messages"].as_array().unwrap();
        let stored = sent.iter().find(|message| message["id"] == "c-1").unwrap();
        assert_eq!(stored["body"], CONTROL_BODY, "{verb}");
        let stored = sent.iter().find(|message| message["id"] == "c-3").unwrap();
        assert_eq!(stored["body"], marks, "{verb}");
        let raw = text(&piped_with(&room, "captain", None, &[verb, "--json"]).stdout);
        assert!(
            !raw.contains(['\u{7f}', '\u{9b}', '\u{2028}', '\u{202e}', '\u{2066}']),
            "{verb}: {raw:?}"
        );
    }
}

#[test]
fn piped_output_keeps_the_json_envelopes_and_every_verb_accepts_json() {
    let room = Room::new();
    let joined = run_ok(room.command("chief").args(["join", "chief"]));
    let joined_flag = run_ok(room.command("chief").args(["join", "chief", "--json"]));
    assert_eq!(joined, joined_flag);
    assert_eq!(joined["seat"], "chief");
    assert_eq!(joined["rebound"], false);
    assert!(
        joined["seat_dir"]
            .as_str()
            .unwrap()
            .ends_with("seats/chief")
    );
    room.ok("captain", &["join", "captain"]);

    let send = ["send", "captain", "--id", "p-1", "--body", "hello"];
    let sent = run_ok(room.command("chief").args(send));
    let again = run_ok(room.command("chief").args(send).arg("--json"));
    assert_eq!(sent, again);
    assert_eq!(sent["receipt"], 1);
    assert_eq!(sent["held"], false);

    for (verb, key) in [(&["who"][..], "seats"), (&["inbox"][..], "messages")] {
        let seat = if verb == ["who"] { "chief" } else { "captain" };
        let plain = run_ok(room.command(seat).args(verb));
        let flagged = run_ok(room.command(seat).args(verb).arg("--json"));
        let setting = run_ok(
            room.command(seat)
                .env("FORMATION_FORMAT", "json")
                .args(verb),
        );
        let unknown = run_ok(
            room.command(seat)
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
            later_seen["seats"][2]["seen"] = "2020-01-01T00:00:00Z".into();
            assert_who_envelope(&later_seen);
            assert_ne!(plain["seats"][2]["seen"], later_seen["seats"][2]["seen"]);
            assert_eq!(who_without_seen(&plain), who_without_seen(&later_seen));
        } else {
            assert_eq!(plain, flagged);
            assert_eq!(plain, setting);
            assert_eq!(plain, unknown);
        }
    }
    let inbox = run_ok(room.command("captain").arg("inbox"));
    assert_eq!(inbox["messages"][0]["body"], "hello");
    assert_eq!(inbox["messages"][0]["receipt"], 1);

    let human = piped_with(&room, "captain", Some("human"), &["inbox"]);
    assert!(text(&human.stdout).starts_with("#1  "));
    assert!(text(&human.stdout).contains("  chief → captain  stored  id p-1\n  hello\n"));

    let tsv = room.run("chief", &["sent"]);
    assert!(text(&tsv.stdout).starts_with("1\tp-1\tcaptain\t"));
    let envelope: Value =
        serde_json::from_slice(&room.run("chief", &["sent", "--json"]).stdout).unwrap();
    assert_eq!(envelope["messages"][0]["id"], "p-1");
    assert_eq!(envelope["total"], 1);
    assert_eq!(envelope["truncated"], false);

    let ack = run_ok(room.command("captain").args(["ack", "1"]));
    let ack_flag = run_ok(room.command("captain").args(["ack", "1", "--json"]));
    assert_eq!(ack, ack_flag);
    assert_eq!(ack["acknowledged"], 1);
}

#[test]
fn failures_are_one_plain_line_for_a_person_and_one_json_object_for_a_machine() {
    let home = Home::new();
    let unset = |format: Option<&str>, extra: &[&str]| {
        let mut cmd = home.command(None, &["who"]);
        cmd.args(extra);
        if let Some(format) = format {
            cmd.env("FORMATION_FORMAT", format);
        }
        cmd.output().unwrap()
    };
    let message = "room required: pass --room or set FORMATION_ROOM";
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
    let room = Room::new();
    room.ok("chief", &["join", "chief"]);
    let args = ["send", "nobody", "--id", "x-1", "--body", "hi"];
    let human = on_terminal(&room, "chief", None, &args);
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    assert!(human.stderr.starts_with("error: "), "{}", human.stderr);
    assert_eq!(human.stderr.lines().count(), 1);
    assert!(human.stderr.contains("not joined"), "{}", human.stderr);

    let mut flagged = args.to_vec();
    flagged.push("--json");
    let machine = on_terminal(&room, "chief", Some("human"), &flagged);
    assert_eq!(machine.status.code(), Some(1));
    assert!(machine.stdout.is_empty());
    let body: Value = serde_json::from_str(machine.stderr.trim()).unwrap();
    assert_eq!(body["code"], "unknown_recipient");
    assert_eq!(machine.stderr.lines().count(), 1);
}

#[cfg(unix)]
#[test]
fn v2_join_returns_group_and_seat_without_seat_dir_or_session_files_and_preserves_legacy() {
    use formation_store::{GroupId, HomeStore, SessionId};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    let run_v2 = |session: Option<&str>, args: &[&str]| {
        let mut cmd = formation_with_home(&root, &home);
        cmd.env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env_remove("FORMATION_ROOM")
            .env_remove("FORMATION_GROUP");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd.arg("--cli-version").arg("2").arg("mail").args(args);
        SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10))
    };

    // A join never creates a group: an unknown ID is refused before anything is written.
    let unknown = run_v2(Some("v2-sess-1"), &["join", "chief", "--group", "g-23"]);
    expect_refusal(&unknown, "group_not_found", None);
    let refusal = text(&unknown.stderr);
    assert!(refusal.contains("`g-23`"), "{refusal}");
    assert!(refusal.contains("group add"), "{refusal}");
    assert!(!home.join("formation.sqlite3").exists());
    bare_group::open(&home, "g-23");

    // 1. V2 join returns group and seat IDs with generation and NO seat_dir.
    let first = ok(&run_v2(
        Some("v2-sess-1"),
        &["join", "chief", "--group", "g-23"],
    ));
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
    human_cmd.env("CODEX_THREAD_ID", "v2-sess-2").args([
        "--cli-version",
        "2",
        "mail",
        "join",
        "chief",
        "--group",
        "g-23",
    ]);
    let rebound_human = support::on_terminal(human_cmd);
    assert!(rebound_human.status.success(), "{}", rebound_human.stderr);
    assert_eq!(
        rebound_human.stdout,
        "Rebound seat chief in group g-23 (replaced session v2-sess-1)\n"
    );
    assert!(!rebound_human.stdout.contains("Seat folder:"));

    // 3. A bound session is refused an unknown group, which stays absent, and a second open group,
    // where it gains no seat.
    let g24 = GroupId::try_new("g-24").unwrap();
    let absent = run_v2(Some("v2-sess-2"), &["join", "captain", "--group", "g-24"]);
    expect_refusal(&absent, "group_not_found", None);
    let snap = HomeStore::open(&home).unwrap().read().unwrap();
    assert_eq!(snap.groups().get(&g24).unwrap(), None);
    drop(snap);
    bare_group::open(&home, "g-24");
    let cross = run_v2(Some("v2-sess-2"), &["join", "captain", "--group", "g-24"]);
    expect_refusal(&cross, "cross_group_conflict", None);
    let snap = HomeStore::open(&home).unwrap().read().unwrap();
    assert!(snap.group(&g24).unwrap().seats().list().unwrap().is_empty());
    drop(snap);

    // 4. Concurrent CLI v2 joins on the same seat serialize atomically with zero session files.
    let mut c1_cmd = formation_with_home(&root, &home);
    c1_cmd.env("CODEX_THREAD_ID", "v2-race-1").args([
        "--cli-version",
        "2",
        "mail",
        "join",
        "racer",
        "--group",
        "g-23",
    ]);
    let mut c2_cmd = formation_with_home(&root, &home);
    c2_cmd.env("CODEX_THREAD_ID", "v2-race-2").args([
        "--cli-version",
        "2",
        "mail",
        "join",
        "racer",
        "--group",
        "g-23",
    ]);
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
    let loser = if winner.as_str() == "v2-race-1" {
        SessionId::try_new("v2-race-2").unwrap()
    } else {
        SessionId::try_new("v2-race-1").unwrap()
    };
    assert_eq!(snap.session_route(&loser).unwrap(), None);
    drop(snap);

    // 5. Coexistence: legacy v1 writer refuses colliding group name and live v2 session, while
    //    succeeding on a distinct legacy room with original seat_dir folder and JSON output.
    let mut v1_collide_group = formation_with_home(&root, &home);
    v1_collide_group.args(["mail", "join", "chief", "--room", "g-23"]);
    expect_refusal(
        &SpawnedChild::spawn(&mut v1_collide_group).wait_within(Duration::from_secs(10)),
        "group_identity_conflict",
        None,
    );

    let mut v1_collide_sess = formation_with_home(&root, &home);
    v1_collide_sess.env("CODEX_THREAD_ID", "v2-sess-2").args([
        "mail",
        "join",
        "chief",
        "--room",
        "legacy-room",
    ]);
    expect_refusal(
        &SpawnedChild::spawn(&mut v1_collide_sess).wait_within(Duration::from_secs(10)),
        "session_route_conflict",
        None,
    );

    let mut v1_ok = formation_with_home(&root, &home);
    v1_ok.env("CODEX_THREAD_ID", "legacy-sess-1").args([
        "mail",
        "join",
        "chief",
        "--room",
        "legacy-room",
    ]);
    let legacy_json = ok(&SpawnedChild::spawn(&mut v1_ok).wait_within(Duration::from_secs(10)));
    let expected_dir = home.join("rooms/legacy-room/seats/chief");
    assert_eq!(legacy_json["seat"], "chief");
    assert_eq!(legacy_json["seat_dir"], expected_dir.to_str().unwrap());
    assert!(legacy_json.get("group").is_none(), "{legacy_json}");
    assert!(expected_dir.is_dir());
    assert!(home.join("sessions/legacy-sess-1").is_file());
}
