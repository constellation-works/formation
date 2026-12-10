//! Process-safety contracts of the CLI test fixtures themselves.
//!
//! These drive `support::SpawnedChild` and `support::process_guard` directly, with children the
//! tests own, so the mail integration target keeps to the product's behavior.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "a test runs fixture children; production code may not"
)]

mod support;

use cw_testkit::TempRoot;
use std::process::Command;
use std::time::{Duration, Instant};

use support::SpawnedChild;
use support::process_guard::{ProcessGuard, ProcessState};

/// A fixture process that stays up until the owning `SpawnedChild` stops it.
fn sleeper() -> SpawnedChild {
    SpawnedChild::spawn(Command::new("sleep").arg("30"))
}

fn pid_t(pid: u32) -> libc::pid_t {
    libc::pid_t::try_from(pid).unwrap()
}

/// Whether signal zero finds the PID, which a zombie still answers until its parent waits.
fn pid_answers(pid: u32) -> bool {
    // SAFETY: signal zero only queries the PID of a child this test has not yet reaped.
    unsafe { libc::kill(pid_t(pid), 0) == 0 }
}

fn assert_child_reaped(pid: u32) {
    let mut status = 0;
    // SAFETY: pid names our former child and status is a valid out pointer.
    let result = unsafe { libc::waitpid(pid_t(pid), &mut status, libc::WNOHANG) };
    assert_eq!(result, -1, "child was not reaped");
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}

fn panic_message(failure: &(dyn std::any::Any + Send)) -> &str {
    failure
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| failure.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic")
}

#[test]
fn a_stale_identity_reads_as_exited_and_leaves_the_live_child_running() {
    let root = TempRoot::new("FORMATION").unwrap();
    let bystander = sleeper();
    let stale = ProcessGuard::new(root.path().join("stale.pid"));
    stale.record_stale(bystander.pid());
    assert_eq!(stale.state(), ProcessState::Exited);
    let live = ProcessGuard::new(root.path().join("live.pid"));
    live.record(bystander.pid());
    assert_eq!(live.state(), ProcessState::Running);
    assert!(!live.exited_within(Duration::from_millis(100)));
}

#[test]
fn a_malformed_identity_reads_as_unknown() {
    let root = TempRoot::new("FORMATION").unwrap();
    let child = sleeper();
    for (name, text) in [
        ("bare.pid", child.pid().to_string()),
        ("empty.pid", String::new()),
        ("word.pid", "not-a-pid token".to_owned()),
        ("init.pid", "1 token".to_owned()),
    ] {
        let guard = ProcessGuard::new(root.path().join(name));
        std::fs::write(guard.path(), text).unwrap();
        assert_eq!(guard.state(), ProcessState::Unknown, "{name}");
        assert!(!guard.exited_within(Duration::from_millis(50)), "{name}");
    }
    let missing = ProcessGuard::new(root.path().join("missing.pid"));
    assert_eq!(missing.state(), ProcessState::Unknown);
    let live = ProcessGuard::new(root.path().join("live.pid"));
    live.record(child.pid());
    assert_eq!(live.state(), ProcessState::Running);
}

#[test]
fn an_exited_unreaped_child_reads_as_exited_before_it_is_reaped() {
    let root = TempRoot::new("FORMATION").unwrap();
    let guard = ProcessGuard::new(root.path().join("exited.pid"));
    // The owner reaps the child if an assertion unwinds; it stays unreaped until `wait_within`.
    let child = SpawnedChild::spawn(Command::new("sh").args(["-c", "exit 0"]));
    guard.record(child.pid());
    assert!(guard.exited_within(Duration::from_secs(5)));
    // The child is unreaped, so its PID still answers a signal-zero probe.
    assert!(pid_answers(child.pid()));
    assert_eq!(guard.state(), ProcessState::Exited);
    child.wait_within(Duration::from_secs(5));
    assert_eq!(guard.state(), ProcessState::Exited);
}

#[test]
fn a_fixture_recorded_identity_matches_the_running_process() {
    let root = TempRoot::new("FORMATION").unwrap();
    let guard = ProcessGuard::new(root.path().join("recorded.pid"));
    let script = format!(
        "import os, signal\n{}\nrecord_identity(os.environ['PIDFILE'])\nassert signal.alarm(10) > 0\nopen(os.environ['PIDFILE'] + '.bounded', 'w')\nsignal.pause()\n",
        support::process_guard::RECORD_IDENTITY_PY
    );
    let mut cmd = Command::new(support::process_guard::python3());
    cmd.args(["-c", &script]).env("PIDFILE", guard.path());
    let mut fixture = SpawnedChild::spawn(&mut cmd);
    // The fixture writes this only if recording its identity had set an alarm.
    let bounded = root.path().join("recorded.pid.bounded");
    fixture.until(Duration::from_secs(5), || bounded.exists().then_some(()));
    assert_eq!(guard.state(), ProcessState::Running);
    // The test spawned this one, so it may stop it. A helper it did not spawn ends on its alarm.
    drop(fixture);
    assert_eq!(guard.state(), ProcessState::Exited);
}

#[test]
fn a_pipe_holder_is_reaped_when_setup_unwinds() {
    let mut pid = None;
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let writer = sleeper();
        pid = Some(writer.pid());
        // Simulate a setup assertion before a pipe can be handed to the leader.
        panic!("fixture setup failed");
    }));
    assert!(failure.is_err());
    assert_child_reaped(pid.unwrap());
}

#[test]
fn output_over_the_capture_limit_names_its_stream_and_cleans_up_within_a_bound() {
    for stream in ["stdout", "stderr"] {
        let script = format!(
            "import sys\nsys.{stream}.buffer.write(b'x' * {})",
            support::MAX_CAPTURED_OUTPUT_BYTES + 1
        );
        let child = SpawnedChild::spawn(
            Command::new(support::process_guard::python3()).args(["-I", "-S", "-c", &script]),
        );
        let pid = child.pid();
        let start = Instant::now();
        let failure = match std::panic::catch_unwind(|| child.wait_within(Duration::from_secs(10)))
        {
            Err(failure) => failure,
            Ok(_) => panic!("output above the capture limit must fail distinctly"),
        };
        let message = panic_message(failure.as_ref());
        assert!(
            message.contains(&format!("child {stream} output exceeded the")),
            "unexpected limit failure: {message}"
        );
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "limit failure cleanup was not bounded: {:?}",
            start.elapsed()
        );
        assert_child_reaped(pid);
    }
}
