//! Integration tests for `formation watch` through the built executable.
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[cfg(unix)]
#[path = "support/bare_group.rs"]
mod bare_group;
mod support;

use cw_testkit::TempRoot;
use serde_json::Value;
#[cfg(unix)]
use std::collections::HashSet;
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::process::ExitStatus;
use std::process::{Command, Output};
#[cfg(unix)]
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(unix)]
use support::SpawnedChild;

struct Room(TempRoot);

impl Room {
    fn new() -> Self {
        Self(TempRoot::new("FORMATION").unwrap())
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn mail_cmd(&self, seat: &str) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.arg("mail")
            .arg("--room")
            .arg(self.0.path())
            .arg("--as")
            .arg(seat);
        cmd
    }

    fn watch_cmd(&self, seat: &str) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.arg("watch")
            .arg("--room")
            .arg(self.0.path())
            .arg("--as")
            .arg(seat);
        cmd
    }

    fn join(&self, seat: &str) {
        let out = self.mail_cmd(seat).args(["join", seat]).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[cfg(unix)]
    fn inbox(&self, seat: &str) -> Value {
        let out = self.mail_cmd(seat).args(["inbox"]).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn watch_ok(&self, seat: &str, args: &[&str]) -> Value {
        let out = self.watch_cmd(seat).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    #[cfg(unix)]
    fn start_reader(&self, seat: &str) -> SpawnedChild {
        SpawnedChild::spawn(self.watch_cmd(seat).arg("run"))
    }

    fn listing(&self, seat: &str) -> Value {
        self.set_ok(seat, &["list", "--json"])
    }

    fn set_run(&self, seat: &str, args: &[&str]) -> Output {
        self.watch_cmd(seat).args(args).output().unwrap()
    }

    fn set_ok(&self, seat: &str, args: &[&str]) -> Value {
        let out = self.set_run(seat, args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn set_refused(&self, seat: &str, args: &[&str]) -> String {
        self.set_refused_body(seat, args)["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn set_refused_body(&self, seat: &str, args: &[&str]) -> Value {
        let out = self.set_run(seat, args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty());
        serde_json::from_slice(&out.stderr).unwrap()
    }

    fn watches(&self, seat: &str) -> Vec<Value> {
        let listing = self.set_ok(seat, &["list", "--json"]);
        listing["watches"].as_array().unwrap().clone()
    }

    /// Make the room's next receipt `i64::MAX` by writing the row just below it, as the room's SQL
    /// fixtures do in the other CLI tests.
    #[cfg(unix)]
    fn seed_last_receipt(&self) {
        let out = self.sql_fixture(
            "import sqlite3 as s,sys; s.connect(sys.argv[1]).executescript(sys.argv[2])",
            &format!(
                "INSERT INTO messages (receipt, sender, recipient, id, body, ack, sent) \
                 VALUES ({}, 'seed', 'seed', 'seed', 'seed', 1, 0);",
                i64::MAX - 1
            ),
        );
        assert!(out.status.success(), "{out:?}");
    }

    fn sql_fixture(&self, script: &str, sql: &str) -> Output {
        self.0
            .command("python3")
            .args(["-c", script])
            .arg(self.path().join("inbox.sqlite3"))
            .arg(sql)
            .output()
            .unwrap()
    }

    #[cfg(unix)]
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

#[cfg(unix)]
/// Version 2 groups in one Formation home, each seat joined from its own session.
struct Groups(TempRoot);

#[cfg(unix)]
impl Groups {
    fn new(groups: &[&str]) -> Self {
        let home = Self(TempRoot::new("FORMATION").unwrap());
        for group in groups {
            bare_group::open(&home.dir(), group);
        }
        home
    }

    fn dir(&self) -> PathBuf {
        self.0.path().join("formation-home")
    }

    fn command(&self, session: &str, args: &[&str]) -> Command {
        let mut cmd = self.without_session(args);
        cmd.env("CODEX_THREAD_ID", session);
        cmd
    }

    /// The CLI run with no agent session in its environment, so only `--as` names a seat.
    fn without_session(&self, args: &[&str]) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", self.dir())
            .env_remove("FORMATION_ROOM")
            .env_remove("FORMATION_GROUP")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env_remove("CODEX_THREAD_ID")
            .args(["--cli-version", "2"])
            .args(args);
        cmd
    }

    fn run(&self, session: &str, args: &[&str]) -> Output {
        support::output_with_input(&mut self.command(session, args), self.0.path(), b"")
    }

    fn run_without_session(&self, args: &[&str]) -> Output {
        support::output_with_input(&mut self.without_session(args), self.0.path(), b"")
    }

    fn ok(&self, session: &str, args: &[&str]) -> Value {
        let out = self.run(session, args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn refused(&self, session: &str, args: &[&str], code: &str) {
        let out = self.run(session, args);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        assert_eq!(refusal_code(&out), code, "{args:?}: {out:?}");
    }

    fn join(&self, session: &str, seat: &str, group: &str) {
        self.ok(session, &["mail", "join", seat, "--group", group]);
    }

    /// Block until mail reaches the inbox of `session`, without acknowledging it.
    fn await_mail(&self, session: &str) -> Vec<Value> {
        let inbox = self.ok(session, &["mail", "inbox", "--wait", "20"]);
        inbox["messages"].as_array().unwrap().clone()
    }

    fn reader(&self, session: &str) -> SpawnedChild {
        let child = SpawnedChild::spawn(&mut self.command(session, &["watch", "run"]));
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.ok(session, &["watch", "list", "--json"])["reader"]["active"].is_null() {
            assert!(Instant::now() < deadline, "the reader never took the lease");
            std::thread::sleep(Duration::from_millis(50));
        }
        child
    }
}

#[cfg(unix)]
fn bounded_utf8(bytes: &[u8], max_bytes: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    if text.len() <= max_bytes {
        return text.into_owned();
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...(truncated {} bytes)", &text[..end], text.len() - end)
}

#[cfg(unix)]
fn describe_exit_status(status: ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit code {code}");
    }
    if let Some(signal) = status.signal() {
        return format!("signal {signal}");
    }
    format!("{status:?}")
}

#[cfg(unix)]
fn assert_reader_exited_cleanly(output: Output) {
    if output.status.success() {
        return;
    }
    const MAX_BOUNDED_BYTES: usize = 2048;
    let stderr = bounded_utf8(&output.stderr, MAX_BOUNDED_BYTES);
    let stdout = bounded_utf8(&output.stdout, MAX_BOUNDED_BYTES);
    panic!(
        "reader exited unsuccessfully ({}); stderr: {stderr:?}; stdout: {stdout:?}",
        describe_exit_status(output.status),
    );
}

#[cfg(unix)]
#[test]
fn refusals_follow_the_output_mode() {
    let room = Room::new();
    room.join("sentry");
    let missing = room.path().join("missing-room");
    let cases: &[(&[&str], &str, &str)] = &[
        (&["list"], "seat_required", "room"),
        (&["stop"], "seat_required", "room"),
        (&["run"], "seat_required", "room"),
        (&["add", "ci", "--", "true"], "seat_required", "room"),
        (&["remove", "ci"], "seat_required", "room"),
        (&["pause", "ci"], "seat_required", "room"),
        (&["resume", "ci"], "seat_required", "room"),
        (&["check", "--", "true"], "seat_required", "room"),
        (
            &["wait", "--probe", "ci=true", "--timeout", "0"],
            "seat_required",
            "room",
        ),
        (&["list", "--as", "ghost"], "unknown_seat", "room"),
        (&["list", "--as", "sentry"], "room_not_found", "missing"),
        (&["list"], "room_required", "none"),
    ];
    for &(args, code, location) in cases {
        let command = || {
            let mut cmd = room.0.command(env!("CARGO_BIN_EXE_formation"));
            cmd.env_remove("FORMATION_FORMAT")
                .env_remove("FORMATION_ROOM")
                .env("CODEX_THREAD_ID", "unjoined-session");
            cmd.arg("watch");
            match location {
                "room" => {
                    cmd.arg("--room").arg(room.path());
                }
                "missing" => {
                    cmd.arg("--room").arg(&missing);
                }
                _ => {}
            }
            cmd.args(args);
            cmd
        };
        let piped = SpawnedChild::spawn(&mut command()).wait_within(Duration::from_secs(10));
        assert_eq!(piped.status.code(), Some(1), "{args:?}");
        assert!(piped.stdout.is_empty());
        let payload: Value = serde_json::from_slice(&piped.stderr).unwrap();
        assert_eq!(payload["code"], code, "{args:?}");
        let expected = format!("error: {}\n", payload["error"].as_str().unwrap());
        let mut human = command();
        human.env("FORMATION_FORMAT", "human");
        let human = SpawnedChild::spawn(&mut human).wait_within(Duration::from_secs(10));
        assert_eq!(human.status.code(), Some(1), "{args:?}");
        assert!(human.stdout.is_empty());
        assert_eq!(
            String::from_utf8(human.stderr).unwrap(),
            expected,
            "{args:?}"
        );
        let terminal = support::on_terminal(command());
        assert_eq!(terminal.status.code(), Some(1), "{args:?}");
        assert!(terminal.stdout.is_empty());
        assert_eq!(terminal.stderr, expected, "{args:?}");
        let mut json = command();
        json.env("FORMATION_FORMAT", "json");
        let json = support::on_terminal(json);
        assert_eq!(json.status.code(), Some(1), "{args:?}");
        assert_eq!(
            serde_json::from_str::<Value>(&json.stderr).unwrap(),
            payload
        );
    }
    let mut flag = room.0.command(env!("CARGO_BIN_EXE_formation"));
    flag.env("CODEX_THREAD_ID", "unjoined-session")
        .env("FORMATION_FORMAT", "human")
        .args(["watch", "--room"])
        .arg(room.path())
        .args(["list", "--json"]);
    let flagged = support::on_terminal(flag);
    assert_eq!(flagged.status.code(), Some(1));
    assert_eq!(
        serde_json::from_str::<Value>(&flagged.stderr).unwrap()["code"],
        "seat_required"
    );
}

#[cfg(unix)]
#[test]
fn item_is_returned_once_and_second_run_expires() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script(
        "probe.sh",
        "#!/bin/sh\nprintf 'fp-1\\tbuild red on main\\n'\n",
    );
    let probe = format!("ci={}", script.display());

    let first = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(first["expired"], false);
    assert_eq!(first["remaining"], 0);
    assert_eq!(first["failed"], serde_json::json!([]));
    assert_eq!(
        first["items"],
        serde_json::json!([{
            "probe": "ci",
            "fingerprint": "fp-1",
            "text": "build red on main",
        }])
    );

    let second = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(second["expired"], true);
    assert_eq!(second["remaining"], 0);
    assert_eq!(second["items"], serde_json::json!([]));
    assert_eq!(second["failed"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn wait_hands_over_a_finished_probe_when_another_is_cancelled_at_the_deadline() {
    let room = Room::new();
    room.join("sentry");
    let fast = "fast=printf 'ready\\tcompleted result\\n'; printf complete > completed.flag";
    let slow = "lag=exec sleep 12";
    let args = ["wait", "--probe", fast, "--probe", slow, "--timeout", "2"];

    let start = Instant::now();
    let first = room.watch_ok("sentry", &args);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "wait outlived its deadline: {:?}",
        start.elapsed()
    );
    assert_eq!(first["expired"], false);
    assert_eq!(first["remaining"], 0);
    assert_eq!(first["failed"], serde_json::json!([]));
    assert_eq!(
        first["items"],
        serde_json::json!([{
            "probe": "fast",
            "fingerprint": "ready",
            "text": "completed result",
        }])
    );
    assert_eq!(
        std::fs::read_to_string(room.path().join("completed.flag")).unwrap(),
        "complete"
    );

    let start = Instant::now();
    let second = room.watch_ok("sentry", &args);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "wait outlived its deadline: {:?}",
        start.elapsed()
    );
    assert_eq!(second["expired"], true);
    assert_eq!(second["remaining"], 0);
    assert_eq!(second["items"], serde_json::json!([]));
    assert_eq!(second["failed"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn interrupted_wait_does_not_handover_a_completed_probe() {
    use formation_core::app::watch::{self, ProbeLimits, ProbeOutput, ProbeRunner};

    struct Interrupted(AtomicBool);

    impl ProbeRunner for Interrupted {
        fn run(
            &self,
            command: &str,
            _: Option<&Path>,
            _: ProbeLimits,
            _: &dyn Fn() -> bool,
        ) -> ProbeOutput {
            if command == "fast" {
                ProbeOutput::Success {
                    stdout: b"ready\tcompleted result\n".to_vec(),
                }
            } else {
                self.0.store(true, Ordering::SeqCst);
                ProbeOutput::Cancelled
            }
        }

        fn stopped(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
    }

    let room = Room::new();
    room.join("sentry");
    let env = formation_core::Env::default().with_mail_options(
        Some(room.path().to_string_lossy().into_owned()),
        Some("sentry".to_owned()),
    );
    let runner = Interrupted(AtomicBool::new(false));
    let interrupted = watch::exec(
        &env,
        watch::Command {
            probes: vec!["fast=fast".into(), "lag=slow".into()],
            every: Duration::from_secs(10),
            timeout: Some(Duration::from_secs(30)),
            runner: &runner,
        },
        |result| result.unwrap(),
    );
    assert!(!interrupted.expired);
    assert!(interrupted.items.is_empty());
    assert!(interrupted.failed.is_empty());
    assert_eq!(interrupted.remaining, 0);

    let next = room.watch_ok(
        "sentry",
        &[
            "wait",
            "--probe",
            "fast=printf 'ready\\tcompleted result\\n'",
            "--timeout",
            "0",
        ],
    );
    assert_eq!(next["expired"], false);
    assert_eq!(next["items"][0]["fingerprint"], "ready");
}

#[cfg(unix)]
#[test]
fn failed_probe_reported_once_until_successful_read() {
    let room = Room::new();
    room.join("sentry");
    let mode_file = room.path().join("mode");
    std::fs::write(&mode_file, "fail").unwrap();
    let script = room.script(
        "flaky.sh",
        &format!(
            "#!/bin/sh\nif [ \"$(cat '{}')\" = 'fail' ]; then\n  printf 'upstream down\\nsecond line\\n' >&2\n  exit 1\nfi\nexit 0\n",
            mode_file.display()
        ),
    );
    let probe = format!("ci={}", script.display());

    let first_fail = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(first_fail["expired"], false);
    assert_eq!(first_fail["items"], serde_json::json!([]));
    assert_eq!(
        first_fail["failed"],
        serde_json::json!([{"probe": "ci", "error": "upstream down"}])
    );

    let repeat_fail = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(repeat_fail["expired"], true);
    assert_eq!(repeat_fail["items"], serde_json::json!([]));
    assert_eq!(repeat_fail["failed"], serde_json::json!([]));

    std::fs::write(&mode_file, "ok").unwrap();
    let recovered = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(recovered["expired"], true);
    assert_eq!(recovered["failed"], serde_json::json!([]));

    std::fs::write(&mode_file, "fail").unwrap();
    let fail_again = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(fail_again["expired"], false);
    assert_eq!(
        fail_again["failed"],
        serde_json::json!([{"probe": "ci", "error": "upstream down"}])
    );
}

#[cfg(unix)]
#[test]
fn line_without_tab_is_reported_as_failed_read_with_line_number() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script(
        "bad-line.sh",
        "#!/bin/sh\nprintf 'fp-1\\tvalid item\\nmissing-tab-line\\n'\n",
    );
    let probe = format!("ci={}", script.display());

    let out = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(out["expired"], false);
    assert_eq!(out["items"], serde_json::json!([]));
    let failed = out["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["probe"], "ci");
    let message = failed[0]["error"].as_str().unwrap();
    assert!(
        message.contains("line 2"),
        "expected line number in error, got: {message}"
    );
}

#[cfg(unix)]
#[test]
fn a_reader_mail_takes_the_last_free_envelope_identifier() {
    let room = Room::new();
    room.join("sentry");
    room.join("captain");
    room.seed_last_receipt();
    let script = room.script(
        "probe.sh",
        "#!/bin/sh\nprintf 'fp-1\\tbuild red on main\\n'\n",
    );
    let command = script.to_str().unwrap();
    room.set_ok("captain", &["add", "ci", "--every", "10", "--", command]);

    let mut reader = room.start_reader("sentry");
    let inbox = reader.until(Duration::from_secs(10), || {
        let inbox = room.inbox("captain");
        (inbox["messages"].as_array().unwrap().len() == 1).then_some(inbox)
    });
    assert_eq!(inbox["messages"][0]["body"], "ci | build red on main");
    assert!(
        inbox["messages"][0]["id"]
            .as_str()
            .unwrap()
            .ends_with(&format!("-{}", i64::MAX))
    );

    room.set_ok("captain", &["stop"]);
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));
}

#[cfg(unix)]
#[test]
fn reader_mails_lines_and_chunks_25_items_into_20_and_5() {
    let room = Room::new();
    room.join("sentry");
    room.join("captain");
    let script = room.script(
        "twenty-five.sh",
        "#!/bin/sh\nidx=1\nwhile [ \"$idx\" -le 25 ]; do\n  printf 'fp-%02d\\titem %02d\\n' \"$idx\" \"$idx\"\n  idx=$((idx + 1))\ndone\n",
    );
    room.set_ok("captain", &["add", "ci", "--", script.to_str().unwrap()]);
    let mut reader = room.start_reader("sentry");
    let inbox = reader.until(Duration::from_secs(10), || {
        let inbox = room.inbox("captain");
        (inbox["messages"].as_array().unwrap().len() == 2).then_some(inbox)
    });
    room.set_ok("captain", &["stop"]);
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));

    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["sender"], "sentry");
    assert_eq!(messages[1]["sender"], "sentry");

    let first_lines: Vec<&str> = messages[0]["body"].as_str().unwrap().lines().collect();
    let second_lines: Vec<&str> = messages[1]["body"].as_str().unwrap().lines().collect();
    assert_eq!(first_lines.len(), 20);
    assert_eq!(second_lines.len(), 5);
    assert_eq!(first_lines[0], "ci | item 01");
    assert_eq!(first_lines[19], "ci | item 20");
    assert_eq!(second_lines[0], "ci | item 21");
    assert_eq!(second_lines[4], "ci | item 25");
}

#[cfg(unix)]
#[test]
fn concurrent_waits_hand_over_each_fingerprint_once_between_them() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script(
        "race.sh",
        "#!/bin/sh\nidx=1\nwhile [ \"$idx\" -le 25 ]; do\n  printf 'fp-%02d\\titem %02d\\n' \"$idx\" \"$idx\"\n  idx=$((idx + 1))\ndone\n",
    );
    let probe = format!("ci={}", script.display());

    let mut cmd_a = room.watch_cmd("sentry");
    cmd_a.args(["wait", "--probe", &probe, "--timeout", "0"]);
    let mut cmd_b = room.watch_cmd("sentry");
    cmd_b.args(["wait", "--probe", &probe, "--timeout", "0"]);

    let child_a = SpawnedChild::spawn(&mut cmd_a);
    let child_b = SpawnedChild::spawn(&mut cmd_b);

    let out_a = child_a.wait_within(Duration::from_secs(15));
    let out_b = child_b.wait_within(Duration::from_secs(15));
    assert!(
        out_a.status.success(),
        "{}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    assert!(
        out_b.status.success(),
        "{}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let body_a: Value = serde_json::from_slice(&out_a.stdout).unwrap();
    let body_b: Value = serde_json::from_slice(&out_b.stdout).unwrap();

    let mut handed = Vec::new();
    for body in [&body_a, &body_b] {
        for item in body["items"].as_array().unwrap() {
            handed.push(item["fingerprint"].as_str().unwrap().to_owned());
        }
    }
    let unique: HashSet<&str> = handed.iter().map(String::as_str).collect();
    assert_eq!(handed.len(), 25, "expected 25 handovers total: {handed:?}");
    assert_eq!(
        unique.len(),
        25,
        "duplicate fingerprint handed over: {handed:?}"
    );
}

#[cfg(unix)]
#[test]
fn wait_returns_20_with_remaining_5_then_other_5() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script(
        "batch.sh",
        "#!/bin/sh\nidx=1\nwhile [ \"$idx\" -le 25 ]; do\n  printf 'fp-%02d\\titem %02d\\n' \"$idx\" \"$idx\"\n  idx=$((idx + 1))\ndone\n",
    );
    let probe = format!("ci={}", script.display());

    let first = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(first["expired"], false);
    assert_eq!(first["remaining"], 5);
    let first_items = first["items"].as_array().unwrap();
    assert_eq!(first_items.len(), 20);
    assert_eq!(first_items[0]["fingerprint"], "fp-01");
    assert_eq!(first_items[19]["fingerprint"], "fp-20");

    let second = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(second["expired"], false);
    assert_eq!(second["remaining"], 0);
    let second_items = second["items"].as_array().unwrap();
    assert_eq!(second_items.len(), 5);
    assert_eq!(second_items[0]["fingerprint"], "fp-21");
    assert_eq!(second_items[4]["fingerprint"], "fp-25");
}

#[cfg(unix)]
#[test]
fn concurrent_long_probes_keep_the_reader_lease_and_enforce_the_timeout() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script(
        "slow.sh",
        concat!(
            "#!/bin/sh\nsleep 300 </dev/null >/dev/null 2>&1 &\nworker=$!\n",
            "trap 'wait \"$worker\"; exit 143' TERM\n",
            "printf '%s\\n%s\\n' \"$worker\" \"$$\" > pids\nwait",
        ),
    );

    let add = room
        .watch_cmd("sentry")
        .current_dir(room.path())
        .args(["add", "slow", "--", script.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(add.status.success(), "{:?}", add.stderr);
    room.set_ok(
        "sentry",
        &[
            "add",
            "overlap",
            "--",
            "sleep 48; printf 'fp\\tcompleted\\n'",
        ],
    );
    let start = Instant::now();
    let mut reader = room.start_reader("sentry");
    let pid = reader.pid();
    let first_beat = reader.until(Duration::from_secs(5), || {
        let active = room.listing("sentry")["reader"]["active"].clone();
        active["last_beat"].as_str().map(str::to_owned)
    });
    let status = reader.until(Duration::from_secs(75), || {
        let listing = room.listing("sentry");
        assert_eq!(listing["reader"]["active"]["pid"], pid);
        (listing["watches"][1]["last_result"] == "read failed").then_some(listing)
    });
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_secs(59),
        "probe ended too early: {elapsed:?}"
    );
    assert_ne!(status["reader"]["active"]["last_beat"], first_beat);
    assert_eq!(status["watches"][0]["last_result"], "ok, 1 item");
    let inbox = room.inbox("sentry");
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["body"], "overlap | completed");
    assert_eq!(
        messages[1]["body"],
        "slow | read failed: probe timed out after 60 seconds"
    );

    reader.terminate().unwrap();
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));
    let stopped = room.listing("sentry");
    assert_eq!(stopped["reader"]["state"], "none");
    assert!(stopped["reader"]["since"].is_string());

    let pid_file = room.path().join("pids");
    let pid_text = std::fs::read_to_string(&pid_file).unwrap();
    let pids: Vec<libc::pid_t> = pid_text
        .lines()
        .map(|line| line.trim().parse::<libc::pid_t>().unwrap())
        .collect();
    assert_eq!(
        pids.len(),
        2,
        "expected grandchild and shell PIDs: {pid_text}"
    );

    for pid in pids {
        assert!(pid > 0);
        // SAFETY: signal 0 probes process existence without delivering a signal.
        let rc = unsafe { libc::kill(pid, 0) };
        let err = std::io::Error::last_os_error().raw_os_error();
        assert!(
            rc == -1 && err == Some(libc::ESRCH),
            "process {pid} still alive after watch exited (rc={rc}, errno={err:?})"
        );
    }
}

fn rows(watches: &[Value]) -> Vec<(&str, &str, &str)> {
    watches
        .iter()
        .map(|watch| {
            (
                watch["name"].as_str().unwrap(),
                watch["to"].as_str().unwrap(),
                watch["state"].as_str().unwrap(),
            )
        })
        .collect()
}

#[test]
fn same_name_watches_are_scoped_to_each_recipient() {
    let room = Room::new();
    room.join("alpha");
    room.join("beta");
    room.set_ok("alpha", &["add", "ci", "--every", "300", "--", "true"]);
    room.set_ok("beta", &["add", "ci", "--", "true"]);
    room.set_ok("beta", &["add", "rel", "--to", "alpha", "--", "true"]);
    let watches = room.watches("beta");
    assert_eq!(
        rows(&watches),
        [
            ("ci", "alpha", "on"),
            ("ci", "beta", "on"),
            ("rel", "alpha", "on")
        ]
    );
    assert_eq!(watches[0]["every_seconds"], 300);
    assert_eq!(watches[1]["every_seconds"], 120);
    assert_eq!(watches[2]["added_by"], "beta");

    let paused = room.set_ok("alpha", &["pause", "ci"]);
    assert_eq!(
        paused,
        serde_json::json!({"name": "ci", "to": "alpha", "state": "paused", "changed": true})
    );
    assert_eq!(
        rows(&room.watches("alpha")),
        [
            ("ci", "alpha", "paused"),
            ("ci", "beta", "on"),
            ("rel", "alpha", "on")
        ]
    );
    let again = room.set_ok("alpha", &["pause", "ci"]);
    assert_eq!(again["changed"], false);

    let resumed = room.set_ok("beta", &["resume", "ci", "--to", "alpha"]);
    assert_eq!(resumed["state"], "on");
    assert_eq!(resumed["changed"], true);

    room.set_ok("beta", &["remove", "ci"]);
    room.set_ok("alpha", &["remove", "rel"]);
    assert_eq!(rows(&room.watches("beta")), [("ci", "alpha", "on")]);
}

#[test]
fn watch_mutations_refuse_a_closed_room_and_reads_stay_available() {
    let room = Room::new();
    room.join("alpha");
    let marker = room.path().join("probe-ran");
    let probe = format!("touch {}", marker.display());
    room.set_ok("alpha", &["add", "ci", "--every", "10", "--", &probe]);
    // The marker `roster close` writes; closing through the command needs a roster and a session.
    let closed = room.sql_fixture(
        "import sqlite3 as s,sys; s.connect(sys.argv[1]).executescript(sys.argv[2])",
        "INSERT INTO room_close VALUES (1, 1, 'alpha');",
    );
    assert!(closed.status.success(), "{closed:?}");

    let before = room.listing("alpha");
    let wait_probe = format!("ci={probe}");
    let cases: &[&[&str]] = &[
        &["add", "late", "--every", "10", "--", "true"],
        &["pause", "ci"],
        &["resume", "ci"],
        &["remove", "ci"],
        &["stop"],
        &["run"],
        &["wait", "--probe", &wait_probe, "--timeout", "0"],
    ];
    for args in cases {
        let body = room.set_refused_body("alpha", args);
        assert_eq!(body["code"], "room_closed", "{args:?}");
        assert_eq!(room.listing("alpha"), before, "{args:?}");
    }
    assert!(!marker.exists());
    room.watch_ok("alpha", &["check", "--", "true"]);
}

#[test]
fn watch_set_refuses_invalid_names_intervals_and_recipients() {
    let room = Room::new();
    room.join("alpha");
    let too_long = "a".repeat(33);
    for name in ["", "Bad", "has_underscore", "has space", too_long.as_str()] {
        assert_eq!(
            room.set_refused("alpha", &["add", name, "--", "true"]),
            "invalid_watch_name",
            "{name:?}"
        );
    }
    assert_eq!(
        room.set_refused("alpha", &["add", "ci", "--to", "ghost", "--", "true"]),
        "unknown_recipient"
    );
    assert_eq!(
        room.set_refused("alpha", &["add", "ci", "--to", "bad name", "--", "true"]),
        "invalid_identifier"
    );
    assert_eq!(
        room.set_refused("alpha", &["add", "ci", "--", " "]),
        "invalid_command"
    );
    assert_eq!(
        room.set_refused("ghost", &["add", "ci", "--", "true"]),
        "unknown_seat"
    );
    assert_eq!(
        room.set_refused("alpha", &["pause", "missing"]),
        "unknown_watch"
    );
    assert_eq!(
        room.set_refused("alpha", &["resume", "missing"]),
        "unknown_watch"
    );
    assert_eq!(
        room.set_refused("alpha", &["remove", "missing"]),
        "unknown_watch"
    );
    assert_eq!(
        room.set_refused("alpha", &["remove", "missing", "--to", "ghost"]),
        "unknown_recipient"
    );
    // An explicitly supplied joined recipient is accepted.
    room.set_ok("alpha", &["add", "explicit", "--to", "alpha", "--", "true"]);
    room.set_ok("alpha", &["remove", "explicit"]);

    let user: Vec<String> = (0..31).map(|index| format!("seat-{index:02}")).collect();
    let mut listed = vec!["admiral".to_owned()];
    listed.extend(user.clone());
    let boundary = Room::new();
    for seat in &user {
        boundary.join(seat);
    }
    let body = boundary.set_refused_body(&user[0], &["add", "ci", "--to", "ghost", "--", "true"]);
    assert_eq!(body["code"], "unknown_recipient");
    assert_eq!(
        body["error"].as_str().unwrap(),
        format!(
            "ghost has not joined this room; joined seats: {}",
            listed.join(", ")
        )
    );
    boundary.set_ok(
        &user[0],
        &["add", "ci", "--to", user[1].as_str(), "--", "true"],
    );

    let mut overflow_user = user.clone();
    overflow_user.push("seat-31".to_owned());
    let crowded = Room::new();
    for seat in &overflow_user {
        crowded.join(seat);
    }
    let body = crowded.set_refused_body(
        &overflow_user[0],
        &["add", "ci", "--to", "ghost", "--", "true"],
    );
    assert_eq!(body["code"], "unknown_recipient");
    assert_eq!(
        body["error"].as_str().unwrap(),
        format!(
            "ghost has not joined this room; joined seats: {} and more",
            listed.join(", ")
        )
    );

    for args in [
        &["add", "ci", "--every", "9", "--", "true"][..],
        &["add", "ci", "--every", "soon", "--", "true"],
        &["add", "ci"],
        &["--probe", "a=true"],
        &["--timeout", "5", "list"],
        &["wait", "--probe", "a=true", "--to", "alpha"],
    ] {
        assert_eq!(
            room.set_run("alpha", args).status.code(),
            Some(2),
            "{args:?}"
        );
    }
    assert!(room.watches("alpha").is_empty());
}

#[cfg(unix)]
#[test]
fn watch_round_trips_command_directory_interval_state_and_attribution() {
    let room = Room::new();
    room.join("alpha");
    room.join("beta");
    let dir = std::fs::canonicalize(room.path()).unwrap().join("work");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(
        dir.join("probe.sh"),
        "#!/bin/sh\nprintf '%s|' \"$@\"\npwd\n",
    )
    .unwrap();

    let out = room
        .watch_cmd("alpha")
        .current_dir(&dir)
        .args(["add", "args", "--to", "beta", "--every", "45", "--"])
        .args(["sh", "./probe.sh", "two words", "it's", "$HOME", ""])
        .output()
        .unwrap();
    assert!(out.status.success());
    let added: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(added["replaced"], false);
    assert_eq!(added["to"], "beta");

    let watches = room.watches("beta");
    assert_eq!(watches.len(), 1);
    let watch = &watches[0];
    assert_eq!(watch["name"], "args");
    assert_eq!(watch["to"], "beta");
    assert_eq!(watch["every_seconds"], 45);
    assert_eq!(watch["state"], "on");
    assert_eq!(watch["added_by"], "alpha");
    assert_eq!(watch["cwd"], dir.to_str().unwrap());
    assert!(watch["added_at"].as_str().unwrap().ends_with('Z'));
    assert!(watch["last_read"].is_null());
    assert!(watch["last_result"].is_null());
    assert_eq!(watch["sent"], 0);

    let ran = Command::new("sh")
        .args(["-c", watch["command"].as_str().unwrap()])
        .current_dir(watch["cwd"].as_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(ran.stdout).unwrap(),
        format!("two words|it's|$HOME||{}\n", dir.display())
    );

    let single = room
        .watch_cmd("alpha")
        .args(["add", "pipe", "--", "echo a | cat"])
        .output()
        .unwrap();
    assert!(single.status.success());
    let stored = room.watches("alpha");
    assert_eq!(stored[1]["command"], "echo a | cat");
}

#[cfg(unix)]
#[test]
fn replacing_a_watch_keeps_fingerprints_and_removing_it_forgets_them() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script(
        "probe.sh",
        "#!/bin/sh\nprintf 'fp-1\\tred\\nfp-2\\tblue\\n'\n",
    );
    let command = script.to_str().unwrap();
    let probe = format!("ci={command}");
    room.set_ok("sentry", &["add", "ci", "--", command]);
    let first = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    assert_eq!(room.watches("sentry")[0]["sent"], 2);

    room.set_ok("sentry", &["pause", "ci"]);
    let replaced = room.set_ok("sentry", &["add", "ci", "--every", "30", "--", "true"]);
    assert_eq!(replaced["replaced"], true);
    let watches = room.watches("sentry");
    assert_eq!(watches.len(), 1);
    assert_eq!(watches[0]["state"], "on");
    assert_eq!(watches[0]["every_seconds"], 30);
    assert_eq!(watches[0]["command"], "true");
    assert_eq!(watches[0]["sent"], 2);
    let second = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(second["items"], serde_json::json!([]));

    let removed = room.set_ok("sentry", &["remove", "ci"]);
    assert_eq!(removed["forgotten"], 2);
    assert!(room.watches("sentry").is_empty());
    room.set_ok("sentry", &["add", "ci", "--", "true"]);
    assert_eq!(room.watches("sentry")[0]["sent"], 0);
    let third = room.watch_ok("sentry", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(third["items"].as_array().unwrap().len(), 2);
}

#[cfg(unix)]
#[test]
fn replacing_a_failed_watch_mails_the_new_failure_once() {
    let room = Room::new();
    room.join("alpha");
    let first = room.script("first.sh", "#!/bin/sh\necho 'first failure' >&2\nexit 1\n");
    let second = room.script(
        "second.sh",
        "#!/bin/sh\necho 'second failure' >&2\nexit 2\n",
    );
    room.set_ok(
        "alpha",
        &["add", "ci", "--every", "10", "--", first.to_str().unwrap()],
    );
    let mut reader = room.start_reader("alpha");
    reader.until(Duration::from_secs(10), || {
        (room.inbox("alpha")["messages"].as_array().unwrap().len() == 1).then_some(())
    });
    room.set_ok(
        "alpha",
        &["add", "ci", "--every", "10", "--", second.to_str().unwrap()],
    );
    reader.until(Duration::from_secs(10), || {
        (room.inbox("alpha")["messages"].as_array().unwrap().len() == 2).then_some(())
    });
    let first_read = room.watches("alpha")[0]["last_read"].clone();
    reader.until(Duration::from_secs(15), || {
        (room.watches("alpha")[0]["last_read"] != first_read).then_some(())
    });
    room.set_ok("alpha", &["stop"]);
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));

    let inbox = room.inbox("alpha");
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["body"], "ci | read failed: first failure");
    assert_eq!(messages[1]["body"], "ci | read failed: second failure");
    let row = room.sql_fixture(
        "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchone()[0])",
        "SELECT error FROM watch_failure WHERE seat='alpha' AND probe='ci'",
    );
    assert!(row.status.success(), "{row:?}");
    assert_eq!(String::from_utf8(row.stdout).unwrap(), "second failure\n");
}

#[test]
fn list_in_an_empty_room_reports_no_reader_and_no_watches() {
    let room = Room::new();
    room.join("alpha");
    let listing = room.set_ok("alpha", &["list", "--json"]);
    assert_eq!(
        listing,
        serde_json::json!({
            "reader": {"state": "none", "since": null, "active": null, "standbys": []},
            "watches": []
        })
    );
    let text = room.set_run("alpha", &["list"]);
    assert_eq!(String::from_utf8_lossy(&text.stdout), "reader: none\n");
    assert_eq!(
        String::from_utf8_lossy(&text.stderr),
        "No watches in this room.\n"
    );
}

#[cfg(unix)]
#[test]
fn live_reader_picks_up_edits_and_honors_each_watch_schedule() {
    let room = Room::new();
    for seat in ["reader", "alpha", "beta"] {
        room.join(seat);
    }
    let mut reader = SpawnedChild::spawn(
        room.watch_cmd("reader")
            .env("TEST_PROBE_MARKER", "reader-env")
            .env("TEST_CONTROL_PASSES", room.path().join("passes"))
            .arg("run"),
    );
    let pid = reader.pid();
    reader.until(Duration::from_secs(5), || {
        (room.listing("reader")["reader"]["active"]["pid"] == pid).then_some(())
    });
    let fast = room.path().join("fast");
    let slow = room.path().join("slow");
    for path in [&fast, &slow] {
        std::fs::create_dir(path).unwrap();
        std::fs::write(
            path.join("input"),
            path.file_name().unwrap().as_encoded_bytes(),
        )
        .unwrap();
    }
    let probe = "read_label=$(cat input) || exit 1; date +%s >> reads; \
                 printf 'fp\\t%s %s\\n' \"$read_label\" \"$TEST_PROBE_MARKER\"";
    for (path, seat, interval) in [(&fast, "alpha", "10"), (&slow, "beta", "15")] {
        let add = room
            .watch_cmd("reader")
            .current_dir(path)
            .args([
                "add", "test", "--to", seat, "--every", interval, "--", probe,
            ])
            .output()
            .unwrap();
        assert!(add.status.success(), "{:?}", add.stderr);
    }
    reader.until(Duration::from_secs(20), || {
        let listing = room.listing("reader");
        assert_eq!(listing["reader"]["active"]["pid"], pid);
        listing["watches"]
            .as_array()
            .unwrap()
            .iter()
            .all(|watch| watch["last_result"] == "ok, 1 item")
            .then_some(())
    });
    assert_eq!(
        room.inbox("alpha")["messages"][0]["body"],
        "test | fast reader-env"
    );
    assert_eq!(
        room.inbox("beta")["messages"][0]["body"],
        "test | slow reader-env"
    );
    let reads = |path: &Path| {
        std::fs::read_to_string(path.join("reads"))
            .unwrap()
            .lines()
            .map(|line| line.parse::<u64>().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(reads(&slow).len(), 1);
    let fast_reads = reader.until(Duration::from_secs(15), || {
        let reads = reads(&fast);
        (reads.len() >= 2).then_some(reads)
    });
    assert!(fast_reads[1].saturating_sub(fast_reads[0]) >= 10);
    assert_eq!(reads(&slow).len(), 1);
    room.set_ok("reader", &["pause", "test", "--to", "alpha"]);
    room.set_ok("reader", &["remove", "test", "--to", "beta"]);
    let fast_count = reads(&fast).len();

    // Observe two control passes without starting a competing list process every 100 ms.
    room.set_ok(
        "reader",
        &[
            "add",
            "control",
            "--every",
            "10",
            "--",
            r#"printf x >> "$TEST_CONTROL_PASSES""#,
        ],
    );
    let passes = room.path().join("passes");
    reader.until(Duration::from_secs(30), || {
        (std::fs::metadata(&passes).ok()?.len() >= 2).then_some(())
    });
    assert_eq!(reads(&fast).len(), fast_count);
    assert_eq!(reads(&slow).len(), 1);
    assert_eq!(room.inbox("alpha")["messages"].as_array().unwrap().len(), 1);
    room.set_ok("reader", &["stop"]);
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));
    let post_stop = room.listing("reader");
    assert_eq!(post_stop["reader"]["state"], "stopped");
    assert!(post_stop["reader"]["active"].is_null());
    assert_eq!(post_stop["reader"]["standbys"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn standby_takes_over_after_kill_and_stop_exits_all_invocations() {
    let room = Room::new();
    for seat in ["alpha", "beta", "recipient"] {
        room.join(seat);
    }
    let probe = concat!(
        "printf 'same\\tfirst item\\n'\n",
        "if [ -f new-item ]; then printf 'new\\tsecond item\\n'; fi",
    );
    let add = room
        .watch_cmd("recipient")
        .current_dir(room.path())
        .args(["add", "ci", "--every", "10", "--", probe])
        .output()
        .unwrap();
    assert!(add.status.success(), "{:?}", add.stderr);
    room.set_ok("recipient", &["add", "control", "--", "true"]);
    let mut alpha = room.start_reader("alpha");
    let beta = room.start_reader("beta");
    let alpha_pid = alpha.pid();
    let beta_pid = beta.pid();
    let elected = alpha.until(Duration::from_secs(8), || {
        let listing = room.listing("recipient");
        let status = &listing["reader"];
        (status["active"].is_object() && status["standbys"][0].is_object()).then(|| status.clone())
    });
    assert_eq!(elected["state"], "live");
    let (seat, mut holder, mut standby) = if elected["active"]["pid"] == alpha_pid {
        ("alpha", alpha, beta)
    } else {
        assert_eq!(elected["active"]["pid"], beta_pid);
        ("beta", beta, alpha)
    };
    assert_eq!(elected["standbys"].as_array().unwrap().len(), 1);
    assert_eq!(elected["standbys"][0]["pid"], standby.pid());
    let standby_seat = elected["standbys"][0]["seat"].as_str().unwrap();
    let table = room.set_run("recipient", &["list"]);
    let header = String::from_utf8_lossy(&table.stdout);
    assert!(header.starts_with(&format!("reader: {seat}, pid {}", holder.pid())));
    assert!(header.contains(&format!("; standby: {standby_seat}, pid {}", standby.pid())));
    let control_read = holder.until(Duration::from_secs(5), || {
        let inbox = room.inbox("recipient");
        let messages = inbox["messages"].as_array().unwrap();
        assert!(messages.len() <= 1);
        let first = messages.first()?;
        assert_eq!(first["sender"], seat);
        let read = room.watches("recipient")[1]["last_read"].clone();
        read.is_string().then_some(read)
    });

    holder.kill().unwrap();
    assert!(!holder.wait_within(Duration::from_secs(5)).status.success());
    std::fs::write(room.path().join("new-item"), "").unwrap();
    let standby_pid = standby.pid();
    standby.until(Duration::from_secs(60), || {
        let listing = room.listing("recipient");
        let status = &listing["reader"];
        (status["active"]["pid"] == standby_pid
            && status["standbys"].as_array().unwrap().is_empty()
            && listing["watches"][0]["sent"] == 2)
            .then_some(())
    });
    assert_eq!(room.watches("recipient")[1]["last_read"], control_read);
    let inbox = room.inbox("recipient");
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1]["sender"], standby_seat);
    assert_eq!(messages[1]["body"], "ci | second item");

    let replacement = room.start_reader(seat);
    let replacement_pid = replacement.pid();
    standby.until(Duration::from_secs(5), || {
        let listing = room.listing("recipient");
        (listing["reader"]["standbys"][0]["pid"] == replacement_pid).then_some(())
    });
    room.set_ok("recipient", &["stop"]);
    assert_reader_exited_cleanly(standby.wait_within(Duration::from_secs(5)));
    assert_reader_exited_cleanly(replacement.wait_within(Duration::from_secs(5)));
    let listing = room.listing("recipient");
    assert_eq!(listing["reader"]["state"], "stopped");
    assert!(listing["reader"]["active"].is_null());
    assert!(listing["reader"]["since"].is_string());
    assert_eq!(listing["reader"]["standbys"], serde_json::json!([]));
    let table = room.set_run("recipient", &["list"]);
    assert!(String::from_utf8_lossy(&table.stdout).starts_with("reader: stopped since "));

    let mut restarted = room.start_reader(seat);
    let restarted_pid = restarted.pid();
    restarted.until(Duration::from_secs(5), || {
        let listing = room.listing("recipient");
        (listing["reader"]["active"]["pid"] == restarted_pid).then_some(())
    });
    room.set_ok("recipient", &["stop"]);
    assert_reader_exited_cleanly(restarted.wait_within(Duration::from_secs(5)));
}

/// Run `check` on a command that must fail: exit 1, nothing on stdout, and the error document.
#[cfg(unix)]
fn check_error(room: &Room, seat: &str, command: &str) -> Value {
    let out = room.set_run(seat, &["check", "--", command]);
    assert_eq!(out.status.code(), Some(1), "{command}");
    assert!(out.stdout.is_empty());
    serde_json::from_slice(&out.stderr).unwrap()
}

#[cfg(unix)]
#[test]
fn check_prints_parsed_items_and_the_first_real_read_sends_them_once() {
    let room = Room::new();
    room.join("sentry");
    room.join("captain");
    let runs = room.path().join("runs");
    let script = room.script(
        "probe.sh",
        &format!(
            "#!/bin/sh\necho run >> '{}'\n{}",
            runs.display(),
            concat!(
                "printf 'fp-1\\tbuild red on main\\nfp-1\\tsame item again\\n",
                "fp-2\\tlint failed\\n'\n",
            ),
        ),
    );
    let command = script.to_str().unwrap();

    let checked = room.set_ok("sentry", &["check", "--", command]);
    assert_eq!(
        checked,
        serde_json::json!({"items": [
            {"fingerprint": "fp-1", "text": "build red on main"},
            {"fingerprint": "fp-2", "text": "lint failed"},
        ]})
    );
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "run\n");
    // A dry run leaves the room as it was: no watch, no reader lease and no mail.
    assert_eq!(room.listing("sentry")["watches"], serde_json::json!([]));
    assert_eq!(room.listing("sentry")["reader"]["state"], "none");
    assert_eq!(room.inbox("captain")["messages"], serde_json::json!([]));

    room.set_ok("captain", &["add", "ci", "--every", "10", "--", command]);
    let mut reader = room.start_reader("sentry");
    let inbox = reader.until(Duration::from_secs(10), || {
        let inbox = room.inbox("captain");
        (inbox["messages"].as_array().unwrap().len() == 1).then_some(inbox)
    });
    assert_eq!(
        inbox["messages"][0]["body"],
        "ci | build red on main\nci | lint failed"
    );

    // The reader makes a second pass once the interval has passed. It mails nothing new.
    let first_read = room.watches("captain")[0]["last_read"].clone();
    reader.until(Duration::from_secs(15), || {
        (room.watches("captain")[0]["last_read"] != first_read).then_some(())
    });
    assert_eq!(
        room.inbox("captain")["messages"].as_array().unwrap().len(),
        1
    );
    let watches = room.watches("captain");
    assert_eq!(watches[0]["sent"], 2);
    assert_eq!(watches[0]["last_result"], "ok, 2 items");

    room.set_ok("captain", &["stop"]);
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));
}

#[cfg(unix)]
#[test]
fn check_reports_an_empty_result_as_success() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script("quiet.sh", "#!/bin/sh\nexit 0\n");

    let out = room.set_run("sentry", &["check", "--", script.to_str().unwrap()]);
    assert!(out.status.success(), "{:?}", out.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        serde_json::json!({"items": []})
    );
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "No items: the command printed nothing.\n"
    );
}

#[cfg(unix)]
#[test]
fn check_points_at_the_line_that_breaks_the_contract() {
    let room = Room::new();
    room.join("sentry");
    let no_tab = room.script(
        "no-tab.sh",
        "#!/bin/sh\nprintf 'fp-1\\tfine\\nbare text\\n'\n",
    );
    let no_fingerprint = room.script(
        "no-fingerprint.sh",
        "#!/bin/sh\nprintf 'fp-1\\tfine\\n\\tno fingerprint\\n'\n",
    );

    assert_eq!(
        check_error(&room, "sentry", no_tab.to_str().unwrap()),
        serde_json::json!({
            "code": "probe_contract",
            "error": "probe output breaks the contract: line 2: expected <fingerprint><TAB><text>",
        })
    );
    assert_eq!(
        check_error(&room, "sentry", no_fingerprint.to_str().unwrap()),
        serde_json::json!({
            "code": "probe_contract",
            "error": concat!(
                "probe output breaks the contract: ",
                "line 2: fingerprint must be 1 to 200 characters",
            ),
        })
    );
}

#[cfg(unix)]
#[test]
fn check_reports_a_failed_run_with_its_first_diagnostic_line() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script(
        "broken.sh",
        "#!/bin/sh\necho 'upstream unavailable' >&2\nexit 3\n",
    );

    assert_eq!(
        check_error(&room, "sentry", script.to_str().unwrap()),
        serde_json::json!({"code": "probe_failed", "error": "upstream unavailable"})
    );
}

#[cfg(unix)]
#[test]
fn check_reports_a_run_past_the_reader_limit() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script("stuck.sh", "#!/bin/sh\nsleep 300\n");

    let started = Instant::now();
    let error = check_error(&room, "sentry", script.to_str().unwrap());
    assert!(
        started.elapsed() >= Duration::from_secs(59),
        "run ended too early: {:?}",
        started.elapsed()
    );
    assert_eq!(
        error,
        serde_json::json!({"code": "probe_failed", "error": "probe timed out after 60 seconds"})
    );
}

#[cfg(unix)]
#[test]
fn check_runs_the_command_from_the_callers_directory() {
    let room = Room::new();
    room.join("sentry");
    let dir = room.path().join("work");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("input"), "from-work").unwrap();

    let out = room
        .watch_cmd("sentry")
        .current_dir(&dir)
        .args(["check", "--", "printf 'fp\\t%s\\n' \"$(cat input)\""])
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        serde_json::json!({"items": [{"fingerprint": "fp", "text": "from-work"}]})
    );
}

#[test]
fn check_requires_a_command_after_double_dash() {
    let room = Room::new();
    room.join("sentry");

    let out = room.set_run("sentry", &["check"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn check_refuses_a_seat_that_has_not_joined() {
    let room = Room::new();
    room.join("sentry");
    let script = room.script("probe.sh", "#!/bin/sh\nprintf 'fp\\tfine\\n'\n");

    assert_eq!(
        check_error(&room, "stranger", script.to_str().unwrap()),
        serde_json::json!({
            "code": "unknown_seat",
            "error": "seat has not joined this room; run `formation mail join` first",
        })
    );
}

/// Build a probe script that steps through `actions` on successive invocations, repeating the last.
#[cfg(unix)]
fn sequence_script(room: &Room, name: &str, actions: &[&str]) -> (PathBuf, PathBuf) {
    let count_file = room.path().join(format!("{name}.count"));
    let mut cases = String::new();
    for (index, action) in actions.iter().enumerate() {
        let step = index + 1;
        let pattern = if step == actions.len() {
            "*".to_owned()
        } else {
            step.to_string()
        };
        cases.push_str(&format!("  {pattern}) {action} ;;\n"));
    }
    let body = format!(
        concat!(
            "#!/bin/sh\n",
            "count_file='{count}'\n",
            "n=0\n",
            "if [ -f \"$count_file\" ]; then n=$(cat \"$count_file\"); fi\n",
            "n=$((n + 1))\n",
            "printf '%s\\n' \"$n\" > \"$count_file\"\n",
            "case \"$n\" in\n",
            "{cases}",
            "esac\n",
        ),
        count = count_file.display(),
        cases = cases,
    );
    let script = room.script(&format!("{name}.sh"), &body);
    (script, count_file)
}

#[cfg(unix)]
fn call_count(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

#[cfg(unix)]
#[test]
fn wait_forgets_after_two_clean_omissions_and_ignores_interleaved_failures() {
    let room = Room::new();
    room.join("alpha");
    room.join("beta");
    let mode_file = room.path().join("mode");
    let script = room.script(
        "state.sh",
        &format!(
            concat!(
                "#!/bin/sh\n",
                "mode=$(cat '{mode}')\n",
                "case \"$mode\" in\n",
                "  present) printf 'fp-1\\tservice degraded\\n' ;;\n",
                "  absent) exit 0 ;;\n",
                "  fail) echo 'probe offline' >&2; exit 1 ;;\n",
                "esac\n",
            ),
            mode = mode_file.display(),
        ),
    );
    let probe = format!("ci={}", script.display());
    let other_probe = format!("other={}", script.display());

    // Initial present on alpha/ci, beta/ci, and alpha/other.
    std::fs::write(&mode_file, "present").unwrap();
    for (seat, spec) in [
        ("alpha", probe.as_str()),
        ("beta", probe.as_str()),
        ("alpha", other_probe.as_str()),
    ] {
        let out = room.watch_ok(seat, &["wait", "--probe", spec, "--timeout", "0"]);
        assert_eq!(out["items"].as_array().unwrap().len(), 1);
    }

    // Single omission followed by return stays quiet and resets the absence streak.
    std::fs::write(&mode_file, "absent").unwrap();
    let miss_one = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(miss_one["expired"], true);
    std::fs::write(&mode_file, "present").unwrap();
    let returned_early = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(returned_early["expired"], true);
    assert_eq!(returned_early["items"], serde_json::json!([]));

    // Interleaved failures after one omission never advance the threshold to two.
    std::fs::write(&mode_file, "absent").unwrap();
    room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    std::fs::write(&mode_file, "fail").unwrap();
    let first_fail = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(
        first_fail["failed"],
        serde_json::json!([{"probe": "ci", "error": "probe offline"}])
    );
    let second_fail = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(second_fail["expired"], true);
    assert_eq!(second_fail["failed"], serde_json::json!([]));
    std::fs::write(&mode_file, "present").unwrap();
    let still_remembered = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(still_remembered["expired"], true);
    assert_eq!(still_remembered["items"], serde_json::json!([]));

    // Two consecutive successful omissions (with a failure between) forget alpha/ci only.
    std::fs::write(&mode_file, "absent").unwrap();
    room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    std::fs::write(&mode_file, "fail").unwrap();
    let mid_fail = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(mid_fail["failed"].as_array().unwrap().len(), 1);
    std::fs::write(&mode_file, "absent").unwrap();
    let forgotten = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(forgotten["expired"], true);

    std::fs::write(&mode_file, "present").unwrap();
    let renotified = room.watch_ok("alpha", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(renotified["expired"], false);
    assert_eq!(renotified["items"].as_array().unwrap().len(), 1);
    assert_eq!(renotified["items"][0]["fingerprint"], "fp-1");

    // Same watch name for beta and other watch name for alpha remain untouched.
    let beta = room.watch_ok("beta", &["wait", "--probe", &probe, "--timeout", "0"]);
    assert_eq!(beta["expired"], true);
    assert_eq!(beta["items"], serde_json::json!([]));
    let other = room.watch_ok(
        "alpha",
        &["wait", "--probe", &other_probe, "--timeout", "0"],
    );
    assert_eq!(other["expired"], true);
    assert_eq!(other["items"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn reader_mails_returning_conditions_after_two_omissions_scoped_by_watch() {
    let room = Room::new();
    for seat in ["sentry", "alpha", "beta"] {
        room.join(seat);
    }

    let (cycle_alpha, cycle_alpha_count) = sequence_script(
        &room,
        "cycle-alpha",
        &[
            "printf 'fp-1\\talpha alert\\n'",
            "exit 0",
            "exit 0",
            "printf 'fp-1\\talpha alert\\n'",
        ],
    );
    let (cycle_beta, cycle_beta_count) =
        sequence_script(&room, "cycle-beta", &["printf 'fp-1\\tbeta alert\\n'"]);
    let (flicker, flicker_count) = sequence_script(
        &room,
        "flicker",
        &[
            "printf 'fp-f\\tflicker alert\\n'",
            "exit 0",
            "printf 'fp-f\\tflicker alert\\n'",
            "exit 0",
            "printf 'fp-f\\tflicker alert\\n'",
        ],
    );
    let (flaky, flaky_count) = sequence_script(
        &room,
        "flaky",
        &[
            "printf 'fp-k\\tflaky alert\\n'",
            "exit 0",
            "echo 'upstream down' >&2; exit 1",
            "echo 'upstream down' >&2; exit 1",
            "printf 'fp-k\\tflaky alert\\n'",
        ],
    );
    let (fail_gap, fail_gap_count) = sequence_script(
        &room,
        "fail-gap",
        &[
            "printf 'fp-g\\tgap alert\\n'",
            "exit 0",
            "echo 'blip error' >&2; exit 1",
            "exit 0",
            "printf 'fp-g\\tgap alert\\n'",
        ],
    );

    room.set_ok(
        "alpha",
        &[
            "add",
            "cycle",
            "--every",
            "10",
            "--",
            cycle_alpha.to_str().unwrap(),
        ],
    );
    room.set_ok(
        "beta",
        &[
            "add",
            "cycle",
            "--every",
            "10",
            "--",
            cycle_beta.to_str().unwrap(),
        ],
    );
    room.set_ok(
        "alpha",
        &[
            "add",
            "flicker",
            "--every",
            "10",
            "--",
            flicker.to_str().unwrap(),
        ],
    );
    room.set_ok(
        "alpha",
        &[
            "add",
            "flaky",
            "--every",
            "10",
            "--",
            flaky.to_str().unwrap(),
        ],
    );
    room.set_ok(
        "beta",
        &[
            "add",
            "fail-gap",
            "--every",
            "10",
            "--",
            fail_gap.to_str().unwrap(),
        ],
    );

    let mut reader = room.start_reader("sentry");
    reader.until(Duration::from_secs(55), || {
        let ready = call_count(&cycle_alpha_count) >= 4
            && call_count(&cycle_beta_count) >= 4
            && call_count(&flicker_count) >= 5
            && call_count(&flaky_count) >= 5
            && call_count(&fail_gap_count) >= 5;
        if !ready {
            return None;
        }
        let alpha_bodies: Vec<String> = room.inbox("alpha")["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|msg| msg["body"].as_str().unwrap().to_owned())
            .collect();
        let beta_bodies: Vec<String> = room.inbox("beta")["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|msg| msg["body"].as_str().unwrap().to_owned())
            .collect();
        let alpha_done = alpha_bodies
            .iter()
            .filter(|body| *body == "cycle | alpha alert")
            .count()
            == 2
            && alpha_bodies
                .iter()
                .any(|body| body == "flaky | read failed: upstream down");
        let beta_done = beta_bodies
            .iter()
            .filter(|body| *body == "fail-gap | gap alert")
            .count()
            == 2;
        (alpha_done && beta_done).then_some(())
    });

    room.set_ok("sentry", &["stop"]);
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));

    let alpha_bodies: Vec<String> = room.inbox("alpha")["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|msg| msg["body"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        alpha_bodies
            .iter()
            .filter(|body| *body == "cycle | alpha alert")
            .count(),
        2,
        "alpha/cycle should mail twice: {alpha_bodies:?}"
    );
    assert_eq!(
        alpha_bodies
            .iter()
            .filter(|body| *body == "flicker | flicker alert")
            .count(),
        1,
        "alpha/flicker should mail once: {alpha_bodies:?}"
    );
    assert_eq!(
        alpha_bodies
            .iter()
            .filter(|body| *body == "flaky | flaky alert")
            .count(),
        1,
        "alpha/flaky should mail once despite interleaved failures: {alpha_bodies:?}"
    );
    assert_eq!(
        alpha_bodies
            .iter()
            .filter(|body| *body == "flaky | read failed: upstream down")
            .count(),
        1,
        "alpha/flaky failure should mail once: {alpha_bodies:?}"
    );

    let beta_bodies: Vec<String> = room.inbox("beta")["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|msg| msg["body"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        beta_bodies
            .iter()
            .filter(|body| *body == "cycle | beta alert")
            .count(),
        1,
        "beta/cycle must stay isolated from alpha/cycle: {beta_bodies:?}"
    );
    assert_eq!(
        beta_bodies
            .iter()
            .filter(|body| *body == "fail-gap | gap alert")
            .count(),
        2,
        "beta/fail-gap should mail twice after two clean omissions: {beta_bodies:?}"
    );
    assert_eq!(
        beta_bodies
            .iter()
            .filter(|body| *body == "fail-gap | read failed: blip error")
            .count(),
        1,
        "beta/fail-gap failure should mail once: {beta_bodies:?}"
    );
}

#[cfg(unix)]
#[test]
fn returning_condition_reuses_persisted_absence_across_reader_takeover() {
    let room = Room::new();
    for seat in ["alpha", "beta", "recipient"] {
        room.join(seat);
    }
    let (script, count_file) = sequence_script(
        &room,
        "takeover",
        &[
            "printf 'fp-1\\ttakeover alert\\n'",
            "exit 0",
            "exit 0",
            "printf 'fp-1\\ttakeover alert\\n'",
        ],
    );
    room.set_ok(
        "recipient",
        &["add", "ci", "--every", "10", "--", script.to_str().unwrap()],
    );

    let mut first = room.start_reader("alpha");
    let second = room.start_reader("beta");
    let first_pid = first.pid();
    let elected = first.until(Duration::from_secs(8), || {
        let status = room.listing("recipient")["reader"].clone();
        (status["active"].is_object() && status["standbys"][0].is_object()).then_some(status)
    });
    let (first_seat, mut holder, standby_seat, mut standby) =
        if elected["active"]["pid"] == first_pid {
            ("alpha", first, "beta", second)
        } else {
            ("beta", second, "alpha", first)
        };

    // Wait for pass 1 (present -> mailed) and pass 2 (first clean omission -> persisted).
    holder.until(Duration::from_secs(20), || {
        let watches = room.watches("recipient");
        (call_count(&count_file) >= 2 && watches[0]["last_result"] == "ok, 0 items").then_some(())
    });
    assert_eq!(room.watches("recipient")[0]["sent"], 1);
    assert_eq!(
        room.inbox("recipient")["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Gracefully release the first reader so the standby takes over immediately.
    holder.terminate().unwrap();
    assert_reader_exited_cleanly(holder.wait_within(Duration::from_secs(5)));
    let standby_pid = standby.pid();
    standby.until(Duration::from_secs(5), || {
        (room.listing("recipient")["reader"]["active"]["pid"] == standby_pid).then_some(())
    });

    // Pass 3 (second clean omission) forgets fp-1; pass 4 (present) mails it again via standby.
    standby.until(Duration::from_secs(28), || {
        let inbox = room.inbox("recipient");
        (inbox["messages"].as_array().unwrap().len() == 2).then_some(())
    });
    room.set_ok("recipient", &["stop"]);
    assert_reader_exited_cleanly(standby.wait_within(Duration::from_secs(5)));

    let inbox = room.inbox("recipient");
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["sender"], first_seat);
    assert_eq!(messages[0]["body"], "ci | takeover alert");
    assert_eq!(messages[1]["sender"], standby_seat);
    assert_eq!(messages[1]["body"], "ci | takeover alert");
}

#[cfg(unix)]
#[test]
fn stop_around_second_pass_cancels_in_flight_probe_and_fences_late_commit() {
    use formation_core::app::watch::{ProbeLimits, ProbeOutput, ProbeRunner, reader, set};

    /// Which half of the stop race the second probe pass exercises.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Mode {
        /// The probe stops the room, then must observe its own cancellation.
        CancelInFlight,
        /// The probe finishes first; the room is stopped from the reader's own thread after the
        /// completed result is available but before the transactional commit, so the commit must
        /// be refused by the lease fence rather than by the reader's earlier lease check.
        LateResult,
    }

    /// Bound the whole reader run: a regression that keeps the reader alive after the stop
    /// would otherwise loop forever, since the probe-local waits below only bound the worker.
    const FIXTURE_DEADLINE: Duration = Duration::from_secs(20);

    /// Flags its owner when dropped. Parked in a thread-local, it fires when the probe worker
    /// thread exits, which is after the worker has sent its result to the reader.
    struct ExitSignal(Arc<AtomicBool>);

    impl Drop for ExitSignal {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    thread_local! {
        static WORKER_EXIT: std::cell::RefCell<Option<ExitSignal>> =
            const { std::cell::RefCell::new(None) };
    }

    struct SecondPassStop {
        env: formation_core::Env,
        mode: Mode,
        passes: AtomicUsize,
        worker_done: AtomicBool,
        worker_exited: Arc<AtomicBool>,
        exit_wait_timed_out: AtomicBool,
        calls_after_done: AtomicUsize,
        stopped_after_result: AtomicBool,
        saw_cancelled: AtomicBool,
        cancel_timed_out: AtomicBool,
        deadline: Instant,
        deadline_hit: AtomicBool,
    }

    impl SecondPassStop {
        fn stop_room(&self) {
            set::exec(&self.env, set::Command::Stop, |result| {
                result.unwrap();
            });
        }
    }

    impl ProbeRunner for SecondPassStop {
        fn run(
            &self,
            _: &str,
            _: Option<&Path>,
            _: ProbeLimits,
            cancelled: &dyn Fn() -> bool,
        ) -> ProbeOutput {
            let pass = self.passes.fetch_add(1, Ordering::SeqCst) + 1;
            if pass == 1 {
                return ProbeOutput::Success { stdout: Vec::new() };
            }
            match self.mode {
                Mode::CancelInFlight => {
                    self.stop_room();
                    // Production turns a probe panic into a failed probe, so record the timeout
                    // for the test body instead of asserting here.
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !cancelled() {
                        if Instant::now() >= deadline {
                            self.cancel_timed_out.store(true, Ordering::SeqCst);
                            return ProbeOutput::Cancelled;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    self.saw_cancelled.store(true, Ordering::SeqCst);
                    ProbeOutput::Cancelled
                }
                Mode::LateResult => {
                    // The worker publishes its result only after `run` returns. Its thread
                    // exiting is the one signal the result is already in the reader's channel.
                    WORKER_EXIT.with(|slot| {
                        *slot.borrow_mut() = Some(ExitSignal(Arc::clone(&self.worker_exited)));
                    });
                    self.worker_done.store(true, Ordering::SeqCst);
                    ProbeOutput::Success {
                        stdout: b"late\tshould not commit after stop\n".to_vec(),
                    }
                }
            }
        }

        fn stopped(&self) -> bool {
            if Instant::now() >= self.deadline {
                self.deadline_hit.store(true, Ordering::SeqCst);
                return true;
            }
            // The worker publishes after `run` returns, so a poll count from the return cannot say
            // whether the reader has the result yet. Hold each poll that follows the return until
            // the worker thread has exited: the result is then in the channel. Stop on the
            // second such poll. The worker returns instantly while passes are a second apart,
            // so the first poll is the next pass head (before that pass's `pulse`) and the
            // second is the same pass's drain-time check (after `pulse`, before `commit`).
            // Stopping there keeps the revoked-lease `commit` as the reader's next step even
            // when a heartbeat is due: stopping on the first poll would revoke the lease before
            // `pulse`, and a due heartbeat would then exit through `pulse` without draining,
            // leaving the transactional fence unexercised while the state assertions still pass.
            if self.mode == Mode::LateResult && self.worker_done.load(Ordering::SeqCst) {
                let wait_until = Instant::now() + Duration::from_secs(5);
                while !self.worker_exited.load(Ordering::SeqCst) {
                    if Instant::now() >= wait_until {
                        self.exit_wait_timed_out.store(true, Ordering::SeqCst);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                if self.worker_exited.load(Ordering::SeqCst) {
                    let poll = self.calls_after_done.fetch_add(1, Ordering::SeqCst) + 1;
                    if poll == 2 && !self.stopped_after_result.swap(true, Ordering::SeqCst) {
                        self.stop_room();
                    }
                }
            }
            false
        }
    }

    for mode in [Mode::CancelInFlight, Mode::LateResult] {
        let room = Room::new();
        room.join("reader");
        room.set_ok("reader", &["add", "control", "--every", "10", "--", "true"]);
        let env = formation_core::Env::default().with_mail_options(
            Some(room.path().to_string_lossy().into_owned()),
            Some("reader".to_owned()),
        );
        // Backdate the first pass once it completes so the second pass runs immediately without
        // waiting 10 seconds, then trigger `watch stop` on the second pass.
        let runner = SecondPassStop {
            env: env.clone(),
            mode,
            passes: AtomicUsize::new(0),
            worker_done: AtomicBool::new(false),
            worker_exited: Arc::new(AtomicBool::new(false)),
            exit_wait_timed_out: AtomicBool::new(false),
            calls_after_done: AtomicUsize::new(0),
            stopped_after_result: AtomicBool::new(false),
            saw_cancelled: AtomicBool::new(false),
            cancel_timed_out: AtomicBool::new(false),
            deadline: Instant::now() + FIXTURE_DEADLINE,
            deadline_hit: AtomicBool::new(false),
        };
        let (outcome, backdated_read) = std::thread::scope(|scope| {
            let backdate = scope.spawn(|| {
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    if !room.watches("reader")[0]["last_read"].is_null() {
                        let out = room.sql_fixture(
                            "import sqlite3 as s,sys; c=s.connect(sys.argv[1]); \
                             c.execute(sys.argv[2]); c.commit()",
                            "UPDATE watch_set SET last_read = last_read - 20 \
                             WHERE last_read IS NOT NULL",
                        );
                        assert!(out.status.success(), "{out:?}");
                        return room.watches("reader")[0]["last_read"].clone();
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Value::Null
            });
            let outcome = reader::exec(
                &env,
                reader::Command {
                    pid: 4242,
                    runner: &runner,
                    queue: &|_| panic!("a fenced late result must not wake the recipient"),
                },
                |result| result,
            );
            (outcome, backdate.join().unwrap())
        });
        assert!(
            !runner.deadline_hit.load(Ordering::SeqCst),
            "reader outlived the fixture deadline after watch stop ({mode:?})"
        );
        let outcome =
            outcome.unwrap_or_else(|error| panic!("reader::exec failed ({mode:?}): {error}"));
        assert!(!outcome.room.is_empty());
        assert!(runner.passes.load(Ordering::SeqCst) >= 2, "{mode:?}");
        match mode {
            Mode::CancelInFlight => {
                assert!(
                    !runner.cancel_timed_out.load(Ordering::SeqCst),
                    "in-flight probe was not cancelled after watch stop"
                );
                assert!(runner.saw_cancelled.load(Ordering::SeqCst));
            }
            Mode::LateResult => {
                assert!(
                    !runner.exit_wait_timed_out.load(Ordering::SeqCst),
                    "the probe worker never published its late result"
                );
                assert!(
                    runner.calls_after_done.load(Ordering::SeqCst) >= 2,
                    "the reader exited before the revoked-lease commit boundary"
                );
                assert!(
                    runner.stopped_after_result.load(Ordering::SeqCst),
                    "the room was never stopped after the late result was published"
                );
                assert!(!runner.saw_cancelled.load(Ordering::SeqCst));
            }
        }
        let listing = room.listing("reader");
        assert_eq!(listing["reader"]["state"], "stopped", "{mode:?}");
        assert!(listing["reader"]["active"].is_null(), "{mode:?}");
        assert_eq!(
            listing["reader"]["standbys"],
            serde_json::json!([]),
            "{mode:?}"
        );
        // The first pass committed; the revoked second pass wrote neither probe state nor mail.
        let watches = room.watches("reader");
        assert!(!backdated_read.is_null(), "first pass never committed");
        assert_eq!(watches[0]["last_read"], backdated_read, "{mode:?}");
        assert_eq!(watches[0]["last_result"], "ok, 0 items", "{mode:?}");
        assert_eq!(watches[0]["sent"], 0, "{mode:?}");
        assert_eq!(
            room.inbox("reader")["messages"],
            serde_json::json!([]),
            "{mode:?}"
        );
    }
}

/// The `sh` block in the skill's watch reference that registers a repository's watches, without its
/// fence indent.
#[cfg(unix)]
fn skill_watch_snippet(doc: &str) -> String {
    let mut lines = doc.lines();
    let fence = lines.by_ref().find(|line| line.trim() == "```sh").unwrap();
    let indent = fence.len() - fence.trim_start().len();
    let block: Vec<&str> = lines
        .take_while(|line| line.trim() != "```")
        .map(|line| line.get(indent..).unwrap_or(line.trim_start()))
        .collect();
    assert!(
        block.iter().any(|line| line.contains("watch add ci")),
        "the first sh block no longer registers the watches"
    );
    block.join("\n") + "\n"
}

/// The skill's watch snippet reads repository values as data: a value holding `$`, quotes or
/// backticks, equal to the block's end marker, or starting with a colon reaches the probe as the
/// same argument after `watch add` stores it. The roster checks only that each is one line.
#[cfg(unix)]
#[test]
fn skill_watch_snippet_passes_values_to_the_probe_unchanged() {
    let cards = [
        ("hm_1/ws_app", "owner/app", r#"release/$HOME`id`'x"y"#),
        ("VALUES", "VALUES", "VALUES"),
        ("VALUES:", ":VALUES", "::x"),
    ];
    let doc = "watches.md";
    for (selector, repo, branch) in cards {
        let room = Room::new();
        room.join("captain");
        std::fs::create_dir_all(room.path().join("skill/scripts")).unwrap();
        std::fs::create_dir_all(room.path().join("bin")).unwrap();
        for name in ["attention-read.sh", "ci-read.sh"] {
            room.script(
                &format!("skill/scripts/{name}"),
                "#!/bin/sh\nprintf 'fp\\t'\nprintf '%s|' \"$@\"\nprintf '\\n'\n",
            );
        }
        // The snippet's `formation`, as the captain in this room.
        let bin = room.script(
            "bin/formation",
            "#!/bin/sh\n[ \"$1 $2\" = '--cli-version 2' ] || exit 64\nshift 2\nsub=$1 verb=$2\nshift 2\nexec \"$FORMATION_BIN\" \"$sub\" \"$verb\" --room \"$ROOM\" --as captain \"$@\"\n",
        );
        let text = std::fs::read_to_string(format!(
            "{}/../../plugin/skills/formation/references/{doc}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let snippet = skill_watch_snippet(&text)
            .replace("<selector>", selector)
            .replace("<repo>", repo)
            .replace("<base>", branch)
            .replace("formation --cli-version 2 watch run\n", "");

        let mut shell = room.0.command("sh");
        shell
            .args(["-c", &snippet])
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", bin.parent().unwrap().display()),
            )
            .env("HOME", "/fixture")
            .env("formation_skill", room.path().join("skill"))
            .env("FORMATION_BIN", env!("CARGO_BIN_EXE_formation"))
            .env("ROOM", room.path());
        let out = SpawnedChild::spawn(&mut shell).wait_within(Duration::from_secs(30));
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{doc}, {branch}: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        let watches = room.watches("captain");
        for (name, expected) in [
            ("attention", format!("{selector}|")),
            ("ci", format!("{repo}|{branch}|")),
        ] {
            let watch = watches
                .iter()
                .find(|watch| watch["name"] == name)
                .unwrap_or_else(|| panic!("{doc}: no {name} watch in {watches:?}"));
            let checked = room.set_ok(
                "captain",
                &["check", "--", watch["command"].as_str().unwrap()],
            );
            assert_eq!(
                checked["items"][0]["text"], expected,
                "{doc}, {branch}: {name}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn reader_survives_transient_store_io_error_and_resumes_delivering() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode(PathBuf);

    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o600));
        }
    }

    let room = Room::new();
    room.join("sentry");
    room.join("captain");
    let recovered = room.path().join("recovered");
    let script = room.script(
        "after-recovery.sh",
        &format!(
            "#!/bin/sh\nif [ -f '{}' ]; then printf 'fp-1\\tafter recovery\\n'; fi\n",
            recovered.display()
        ),
    );
    room.set_ok(
        "captain",
        &["add", "ci", "--every", "10", "--", script.to_str().unwrap()],
    );

    let err_log = room.path().join("reader.err");
    let err_file = std::fs::File::create(&err_log).unwrap();
    let mut reader =
        SpawnedChild::spawn_with_stderr_file(room.watch_cmd("sentry").arg("run"), err_file);
    let pid = reader.pid();
    reader.until(Duration::from_secs(5), || {
        (room.listing("captain")["reader"]["active"]["pid"] == pid).then_some(())
    });

    let db = room.path().join("inbox.sqlite3");
    let _restore = RestoreMode(db.clone());
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o000)).unwrap();

    // Confirm the reader actually hit a store I/O error and chose to retry instead of exiting.
    reader.until(Duration::from_secs(10), || {
        let log = std::fs::read_to_string(&err_log).ok()?;
        log.contains("watch reader store I/O error; retrying within lease")
            .then_some(())
    });

    // Clear the fault and signal the probe to emit an item once polling resumes.
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&recovered, "").unwrap();

    let inbox = reader.until(Duration::from_secs(20), || {
        let inbox = room.inbox("captain");
        (inbox["messages"].as_array().unwrap().len() == 1).then_some(inbox)
    });
    assert_eq!(inbox["messages"][0]["body"], "ci | after recovery");
    assert_eq!(room.listing("captain")["reader"]["active"]["pid"], pid);

    room.set_ok("captain", &["stop"]);
    assert_reader_exited_cleanly(reader.wait_within(Duration::from_secs(5)));
}

#[cfg(unix)]
#[test]
fn incompatible_schema_ends_watch_run_with_mail_database() {
    let room = Room::new();
    room.join("sentry");
    let bumped = room.sql_fixture(
        "import sqlite3 as s,sys; c=s.connect(sys.argv[1]); c.execute(sys.argv[2]); c.commit()",
        "PRAGMA user_version = 999;",
    );
    assert!(bumped.status.success(), "{bumped:?}");

    let out = SpawnedChild::spawn(room.watch_cmd("sentry").arg("run"))
        .wait_within(Duration::from_secs(5));
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let body: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(body["code"], "mail_database");
    let message = body["error"].as_str().unwrap();
    assert!(
        message.contains("schema version 999"),
        "expected incompatible schema message, got: {message}"
    );
}

#[cfg(unix)]
#[test]
fn mail_database_diagnostic_names_the_sqlite_cause_in_json_and_human_modes() {
    let room = Room::new();
    room.join("sentry");
    let trigger = room.sql_fixture(
        "import sqlite3 as s,sys; c=s.connect(sys.argv[1]); c.executescript(sys.argv[2]); c.commit()",
        "CREATE TABLE parent(id INTEGER PRIMARY KEY); \
         CREATE TABLE child(parent INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED); \
         CREATE TRIGGER fail_commit AFTER INSERT ON watch_set \
         BEGIN INSERT INTO child VALUES(1); END;",
    );
    assert!(trigger.status.success(), "{trigger:?}");

    let json = room.set_refused_body("sentry", &["add", "ci", "--", "true"]);
    assert_eq!(json["code"], "mail_database");
    let json_message = json["error"].as_str().unwrap();
    assert!(
        json_message.contains("FOREIGN KEY constraint failed"),
        "expected SQLite cause in JSON error, got: {json_message}"
    );

    let human = SpawnedChild::spawn(
        room.watch_cmd("sentry")
            .env("FORMATION_FORMAT", "human")
            .args(["add", "ci", "--", "true"]),
    )
    .wait_within(Duration::from_secs(10));
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    let human_message = String::from_utf8(human.stderr).unwrap();
    assert!(
        human_message.starts_with("error: ")
            && human_message.contains("FOREIGN KEY constraint failed"),
        "expected SQLite cause in human error, got: {human_message}"
    );
}

#[cfg(unix)]
fn refusal_code(out: &Output) -> String {
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    error["code"].as_str().unwrap().to_owned()
}

#[cfg(unix)]
#[test]
fn group_watches_deliver_only_to_their_own_group_and_create_no_room() {
    let home = Groups::new(&["g-1", "g-2"]);
    for group in ["g-1", "g-2"] {
        home.join(&format!("{group}-lt"), "orbit-lt", group);
        home.join(&format!("{group}-sgt"), "orbit-sgt", group);
    }
    // The same watch name for the same seat ID, in two groups.
    for group in ["g-1", "g-2"] {
        let probe = format!("printf 'fp\\tfrom {group}\\n'");
        let added = home.ok(
            &format!("{group}-lt"),
            &[
                "watch",
                "add",
                "ci",
                "--to",
                "orbit-sgt",
                "--every",
                "10",
                "--",
                &probe,
            ],
        );
        assert_eq!(added["to"], "orbit-sgt");
    }
    home.ok("g-1-lt", &["watch", "pause", "ci", "--to", "orbit-sgt"]);
    let listed = home.ok("g-1-lt", &["watch", "list", "--json"]);
    assert_eq!(listed["watches"][0]["state"], "paused", "{listed}");
    assert_eq!(listed["watches"].as_array().unwrap().len(), 1, "{listed}");
    home.ok("g-1-lt", &["watch", "resume", "ci", "--to", "orbit-sgt"]);

    let reader = home.reader("g-1-lt");
    let mail = home.await_mail("g-1-sgt");
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert_eq!(mail[0]["sender"], "orbit-lt");
    assert!(mail[0]["body"].as_str().unwrap().contains("from g-1"));
    // g-2 has no reader, so nothing reads its watch or reaches its seats.
    let other = home.ok("g-2-lt", &["watch", "list", "--json"]);
    assert!(other["reader"]["active"].is_null(), "{other}");
    assert!(other["watches"][0]["last_read"].is_null(), "{other}");
    let silent = home.ok("g-2-sgt", &["mail", "inbox"]);
    assert_eq!(silent["messages"], serde_json::json!([]));

    home.ok("g-1-sgt", &["watch", "stop"]);
    let out = reader.wait_within(Duration::from_secs(30));
    assert!(out.status.success(), "{out:?}");
    let removed = home.ok("g-1-lt", &["watch", "remove", "ci", "--to", "orbit-sgt"]);
    assert_eq!(removed["forgotten"], 1, "{removed}");

    // `check` and `wait` work from a group seat too.
    let checked = home.ok("g-1-lt", &["watch", "check", "--", "printf 'a\\tone\\n'"]);
    assert_eq!(checked["items"][0]["fingerprint"], "a", "{checked}");
    let wait = [
        "watch",
        "wait",
        "--probe",
        "p=printf 'a\\tone\\n'",
        "--timeout",
        "0",
    ];
    assert_eq!(
        home.ok("g-1-lt", &wait)["items"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        home.ok("g-1-lt", &wait)["items"].as_array().unwrap().len(),
        0
    );
    for absent in ["rooms", "sessions", "groups"] {
        assert!(!home.dir().join(absent).exists(), "{absent} was created");
    }
}

#[cfg(unix)]
#[test]
fn a_group_watch_belongs_to_the_current_occupant_and_reaches_only_allowed_seats() {
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let home = Groups::new(&["g-1", "g-2"]);
    home.join("colonel-1", "0-colonel", "g-1");
    home.join("lt-1", "orbit-lt", "g-1");
    home.join("outsider", "orbit-lt", "g-2");
    let seat = |name: &str, role: &str, parent: &str| RosterSeat {
        name: name.to_owned(),
        role: role.to_owned(),
        workspace: None,
        workspaces: Vec::new(),
        reports_to: Some(parent.to_owned()),
        model: None,
        effort: None,
        record: None,
    };
    let seats = [
        seat("0-colonel", "colonel", "general"),
        seat("orbit-lt", "lieutenant", "0-colonel"),
    ];
    HomeStore::open(&home.dir())
        .unwrap()
        .write_group(&GroupId::try_new("g-1").unwrap(), |tx| {
            tx.roster().apply_seats(&seats, 1, Some("general"), Some(2))
        })
        .unwrap();

    // Another group's session, an unbound session and unknown or reserved recipients are refused.
    let list = ["watch", "list", "--group", "g-1", "--json"];
    for session in ["outsider", "nobody"] {
        let out = home.run(session, &list);
        assert!(!out.status.success(), "{session}: {out:?}");
        assert!(out.stdout.is_empty(), "{session}: {out:?}");
    }
    let add = |to| ["watch", "add", "ci", "--to", to, "--", "true"];
    home.refused("lt-1", &add("ghost"), "unknown_recipient");
    home.refused("lt-1", &add("admiral"), "reserved_seat");
    // Only the colonel may set a watch that mails the general.
    home.refused("lt-1", &add("general"), "general_via_colonel");
    assert_eq!(home.ok("colonel-1", &add("general"))["to"], "general");
    home.ok("colonel-1", &["watch", "remove", "ci", "--to", "general"]);

    // Handing the seat to a new session ends the old occupant's reader; the new one takes over.
    let reader = home.reader("lt-1");
    home.join("lt-2", "orbit-lt", "g-1");
    let ended = reader.wait_within(Duration::from_secs(30));
    assert!(!ended.status.success(), "{ended:?}");
    assert_eq!(refusal_code(&ended), "unauthorized_session", "{ended:?}");
    let stale = home.run("lt-1", &list);
    assert!(!stale.status.success(), "{stale:?}");
    let successor = home.reader("lt-2");
    home.ok("lt-2", &["watch", "stop"]);
    let stopped = successor.wait_within(Duration::from_secs(30));
    assert!(stopped.status.success(), "{stopped:?}");
}

#[cfg(unix)]
#[test]
fn a_retired_sole_colonel_cannot_deliver_a_watch_to_the_general() {
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let home = Groups::new(&["g-1", "g-2"]);
    home.join("colonel-1", "0-colonel", "g-1");
    home.join("lt-1", "orbit-lt", "g-1");
    home.join("g2-colonel", "0-colonel", "g-2");

    // Without an applied roster, a watch for the general still refuses with `no_roster`.
    home.refused(
        "g2-colonel",
        &["watch", "add", "ci", "--to", "general", "--", "true"],
        "no_roster",
    );

    // The applied roster contains only the colonel seat.
    let seats = [RosterSeat {
        name: "0-colonel".to_owned(),
        role: "colonel".to_owned(),
        workspace: None,
        workspaces: Vec::new(),
        reports_to: Some("general".to_owned()),
        model: None,
        effort: None,
        record: None,
    }];
    HomeStore::open(&home.dir())
        .unwrap()
        .write_group(&GroupId::try_new("g-1").unwrap(), |tx| {
            tx.roster().apply_seats(&seats, 1, Some("general"), Some(2))
        })
        .unwrap();

    home.ok(
        "colonel-1",
        &[
            "watch",
            "add",
            "ci",
            "--to",
            "general",
            "--",
            "printf 'fp\\tfrom-colonel\\n'",
        ],
    );

    // Retire the sole colonel. A reader under another seat must record the delivery
    // refusal as `general_via_colonel`, because a roster is applied, not `no_roster`.
    HomeStore::open(&home.dir())
        .unwrap()
        .write_group(&GroupId::try_new("g-1").unwrap(), |tx| {
            tx.seats().retire("0-colonel", 1, 1_700_000_000)
        })
        .unwrap();

    let mut reader = home.reader("lt-1");
    let listed = reader.until(Duration::from_secs(30), || {
        let listed = home.ok("lt-1", &["watch", "list", "--json"]);
        listed["watches"][0]["last_result"]
            .as_str()
            .is_some_and(|result| result.starts_with("refused:"))
            .then_some(listed)
    });
    home.ok("lt-1", &["watch", "stop"]);
    let ended = reader.wait_within(Duration::from_secs(30));
    assert!(ended.status.success(), "{ended:?}");
    let watches = listed["watches"].as_array().unwrap();
    assert_eq!(watches.len(), 1, "{listed}");
    assert_eq!(watches[0]["to"], "general", "{listed}");
    assert_eq!(
        watches[0]["last_result"], "refused: general_via_colonel",
        "{listed}"
    );
    assert_eq!(watches[0]["sent"], 0, "{listed}");

    let store = HomeStore::open(&home.dir()).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-1").unwrap()).unwrap();
    let mail = group.messages().unread("general").unwrap();
    assert!(mail.is_empty(), "mail was delivered to the general");
}

#[cfg(unix)]
#[test]
fn closing_a_group_ends_its_reader_and_refuses_new_watches() {
    use formation_store::contract::{CloseGroup, GroupCloseKind};
    use formation_store::{GroupId, HomeStore};

    let home = Groups::new(&["g-1"]);
    home.join("lt-1", "orbit-lt", "g-1");
    let reader = home.reader("lt-1");
    let id = GroupId::try_new("g-1").unwrap();
    HomeStore::open(&home.dir())
        .unwrap()
        .write(|tx| {
            let revision = tx.groups().get(&id)?.unwrap().revision;
            tx.groups().close(
                &id,
                &CloseGroup {
                    expected_revision: revision,
                    kind: GroupCloseKind::Verified,
                    actor: Some("orbit-lt"),
                    reason: "done",
                    at: 1_700_000_000,
                    affected_ids: &[],
                    evidence_refs: &[],
                    successors: &[],
                },
            )
        })
        .unwrap();
    let ended = reader.wait_within(Duration::from_secs(30));
    assert!(ended.status.success(), "{ended:?}");

    // The former occupant's session has no route into the closed group, so the caller check
    // refuses it before any mutation reaches the closed-state guard.
    let add = ["watch", "add", "ci", "--group", "g-1", "--", "true"];
    home.refused("lt-1", &add, "unauthorized_session");

    // A caller with no agent session that names its seat with `--as` passes the caller check,
    // so the closed group's own guard refuses the same mutation with `group_state`.
    let local = home.run_without_session(&[
        "watch", "add", "ci", "--group", "g-1", "--as", "orbit-lt", "--", "true",
    ]);
    assert!(!local.status.success(), "{local:?}");
    assert!(local.stdout.is_empty(), "{local:?}");
    assert_eq!(refusal_code(&local), "group_state", "{local:?}");
}

#[cfg(unix)]
#[test]
fn closing_a_group_while_a_probe_is_in_flight_ends_the_reader_cleanly() {
    use formation_store::contract::{CloseGroup, GroupCloseKind};
    use formation_store::{GroupId, HomeStore};

    let home = Groups::new(&["g-1"]);
    home.join("lt-1", "orbit-lt", "g-1");
    let started = home.0.path().join("probe-started");
    let release = home.0.path().join("probe-release");
    // The probe reports its item only after the group has closed. The wait is bounded.
    let probe = format!(
        "touch '{}'; n=0; while [ ! -f '{}' ] && [ $n -lt 200 ]; do sleep 0.05; n=$((n+1)); done; \
         printf 'fp\\tafter close\\n'",
        started.display(),
        release.display()
    );
    home.ok("lt-1", &["watch", "add", "ci", "--", &probe]);
    let mut reader = home.reader("lt-1");
    reader.until(Duration::from_secs(10), || started.exists().then_some(()));

    let id = GroupId::try_new("g-1").unwrap();
    let store = HomeStore::open(&home.dir()).unwrap();
    store
        .write(|tx| {
            let revision = tx.groups().get(&id)?.unwrap().revision;
            tx.groups().close(
                &id,
                &CloseGroup {
                    expected_revision: revision,
                    kind: GroupCloseKind::Verified,
                    actor: Some("orbit-lt"),
                    reason: "done",
                    at: 1_700_000_000,
                    affected_ids: &[],
                    evidence_refs: &[],
                    successors: &[],
                },
            )
        })
        .unwrap();
    std::fs::write(&release, "").unwrap();

    let ended = reader.wait_within(Duration::from_secs(30));
    assert_eq!(ended.status.code(), Some(0), "{ended:?}");
    let report: Value = serde_json::from_slice(&ended.stdout).unwrap();
    assert_eq!(report["state"], "exited", "{report}");
    // The completed probe neither recorded its read nor mailed the seat.
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&id).unwrap();
    let watches = group.watch().list().unwrap();
    assert!(watches[0].last_read.is_none(), "a closed group was written");
    let mail = group.messages().unread("orbit-lt").unwrap();
    assert!(mail.is_empty(), "mail was delivered after the close");
}

#[cfg(unix)]
#[test]
fn closing_a_room_while_a_probe_is_in_flight_ends_the_reader_cleanly() {
    let room = Room::new();
    room.join("alpha");
    let started = room.path().join("probe-started");
    let release = room.path().join("probe-release");
    // The probe reports its item only after the room has closed. The wait is bounded.
    let probe = format!(
        "touch '{}'; n=0; while [ ! -f '{}' ] && [ $n -lt 200 ]; do sleep 0.05; n=$((n+1)); done; \
         printf 'fp\\tafter close\\n'",
        started.display(),
        release.display()
    );
    room.set_ok("alpha", &["add", "ci", "--", &probe]);
    let mut reader = room.start_reader("alpha");
    reader.until(Duration::from_secs(10), || started.exists().then_some(()));
    let closed = room.sql_fixture(
        "import sqlite3 as s,sys; s.connect(sys.argv[1]).executescript(sys.argv[2])",
        "INSERT INTO room_close VALUES (1, 1, 'alpha');",
    );
    assert!(closed.status.success(), "{closed:?}");
    std::fs::write(&release, "").unwrap();

    let ended = reader.wait_within(Duration::from_secs(30));
    assert_eq!(ended.status.code(), Some(0), "{ended:?}");
    assert!(room.watches("alpha")[0]["last_read"].is_null());
    assert_eq!(room.inbox("alpha")["messages"], serde_json::json!([]));
}
