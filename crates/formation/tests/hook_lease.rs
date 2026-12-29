//! Claude Stop waiter leases, process loss and watch reader handover.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use support::SpawnedChild;
use support::hook::*;

// Leave 20 seconds before Nextest's 120-second cutoff for polling, scheduling,
// and failure cleanup. Start before setup so earlier work consumes this budget.
const LEASE_TEST_BUDGET: Duration = Duration::from_secs(100);

/// Another process inside a transaction.
struct Peer(SpawnedChild);

impl Peer {
    /// A reader that holds its snapshot of `group`'s database, as a polling waiter does for
    /// an instant.
    fn reading(group: &Group) -> Self {
        Self::hold(
            group,
            "import os, signal, sqlite3, sys; \
             conn = sqlite3.connect(sys.argv[1], isolation_level=None); \
             conn.execute('BEGIN'); \
             conn.execute('SELECT count(*) FROM group_hook_waiter').fetchone(); \
             os.kill(os.getpid(), signal.SIGSTOP); \
             conn.close()",
        )
    }

    /// A newer build part way through its upgrade: it holds the write lock, readers still see
    /// the old version, and [`Self::release`] commits the new one.
    fn upgrading(group: &Group) -> Self {
        Self::hold(
            group,
            "import os, signal, sqlite3, sys; \
             conn = sqlite3.connect(sys.argv[1], isolation_level=None); \
             conn.execute('BEGIN IMMEDIATE'); \
             conn.execute('PRAGMA user_version = 999'); \
             os.kill(os.getpid(), signal.SIGSTOP); \
             conn.execute('COMMIT'); \
             conn.close()",
        )
    }

    /// Return once the process has stopped inside `script`'s transaction.
    fn hold(group: &Group, script: &str) -> Self {
        let mut cmd = group.root.command("python3");
        cmd.args(["-c", script]).arg(group.db());
        let mut child = SpawnedChild::spawn(&mut cmd);
        await_stop(child.child_mut(), PAUSE_DEADLINE);
        Self(child)
    }

    fn pid(&self) -> libc::pid_t {
        libc::pid_t::try_from(self.0.pid()).unwrap()
    }

    /// Let the process close its connection, and wait for it to exit.
    fn release(self) {
        // SAFETY: the fixture spawned this child and has not reaped it.
        assert_eq!(unsafe { libc::kill(self.pid(), libc::SIGCONT) }, 0);
        let out = self.0.wait_within(Duration::from_secs(10));
        assert!(out.status.success(), "{out:?}");
    }
}

fn lease_remaining(elapsed: Duration, limit: Duration) -> Duration {
    LEASE_TEST_BUDGET.saturating_sub(elapsed).min(limit)
}

#[expect(
    clippy::print_stderr,
    reason = "retain the current step if the runner kills the test"
)]
fn lease_step_timeout(started: Instant, step: &str, limit: Duration) -> Duration {
    eprintln!("hook step: {step}");
    let remaining = lease_remaining(started.elapsed(), limit);
    assert!(
        !remaining.is_zero(),
        "hook '{step}' exhausted the test budget"
    );
    remaining
}

/// Effective Nextest kill cutoff for the default profile, read from the active
/// (non-comment) `slow-timeout` policy line. A commented-out line contributes
/// nothing, so commenting the policy out cannot silently keep an old cutoff.
fn effective_nextest_cutoff(config: &str) -> Option<Duration> {
    let mut in_default_profile = false;
    let mut cutoff = None;
    for line in config.lines() {
        let trimmed = line.trim();
        if let Some(section) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            in_default_profile = section == "profile.default";
            continue;
        }
        if !in_default_profile || trimmed.starts_with('#') {
            continue;
        }
        if !trimmed.contains("slow-timeout") {
            continue;
        }
        let code = match trimmed.split_once('#') {
            Some((code, _)) => code,
            None => trimmed,
        };
        let period = code.split("period").nth(1)?.split('"').nth(1)?;
        let period_secs: u64 = period.strip_suffix('s')?.parse().ok()?;
        let after = code.split("terminate-after").nth(1)?;
        let count: u64 = after
            .split('=')
            .nth(1)?
            .split(|ch: char| !ch.is_ascii_digit())
            .find(|part| !part.is_empty())?
            .parse()
            .ok()?;
        cutoff = Some(Duration::from_secs(period_secs * count));
    }
    cutoff
}

/// A process holding a lock on `db` or on its write-ahead index, if any does. The caller
/// must have no connection to `db` open: closing these files drops this process's locks.
fn lock_owner(db: &Path) -> Option<libc::pid_t> {
    let mut index = db.as_os_str().to_owned();
    index.push("-shm");
    [db, Path::new(&index)].into_iter().find_map(|path| {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            // A process that closes the last connection removes the index.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => panic!("open {}: {error}", path.display()),
        };
        conflicting_owner(&file)
    })
}

fn run_group_sql(group: &Group, sql: &str) {
    let db = group.db();
    let mut cmd = group.root.command("python3");
    cmd.args([
        "-c",
        "import sqlite3 as s,sys; s.connect(sys.argv[1]).executescript(sys.argv[2])",
    ])
    .arg(db)
    .arg(sql);
    let out = SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
    assert!(out.status.success(), "{out:?}");
}

fn waiter_row(group: &Group, seat: &str) -> Option<(i64, Option<String>, Option<u32>)> {
    let db = group.db();
    let query = "SELECT token, session_id, pid FROM group_hook_waiter WHERE seat = ?";
    let script = "import json, sqlite3, sys; \
                  conn = sqlite3.connect(sys.argv[1]); \
                  row = conn.execute(sys.argv[2], (sys.argv[3],)).fetchone(); \
                  print(json.dumps(list(row) if row is not None else None))";
    let mut cmd = group.root.command("python3");
    cmd.args(["-c", script]).arg(db).arg(query).arg(seat);
    let out = SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
    assert!(out.status.success(), "{out:?}");
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    let row = value.as_array()?;
    Some((
        row[0].as_i64().unwrap(),
        row[1].as_str().map(str::to_owned),
        row[2].as_u64().map(|pid| u32::try_from(pid).unwrap()),
    ))
}

fn spawn_shipped_claude_hook(group: &Group, event: &str, input: &Value) -> HookProcess {
    let config: Value =
        serde_json::from_str(include_str!("../../../plugin/hooks/claude.json")).unwrap();
    let command = config["hooks"][event][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let mut cmd = group.root.command("sh");
    cmd.env("FORMATION_HOME", group.root.path())
        .args(["-c", command]);
    HookProcess::spawn_command(&mut cmd, group.root.path(), input)
}

#[test]
fn shipped_claude_hooks_use_3300_second_rewake_hold_and_single_waiter() {
    let config: Value =
        serde_json::from_str(include_str!("../../../plugin/hooks/claude.json")).unwrap();
    let prompt_hook = &config["hooks"]["UserPromptSubmit"][0]["hooks"][0];
    assert_eq!(prompt_hook["timeout"], 60);
    assert!(prompt_hook.get("asyncRewake").is_none());
    let prompt_cmd = prompt_hook["command"].as_str().unwrap();
    assert!(prompt_cmd.contains("formation hook --provider claude --event user-prompt"));
    assert!(!prompt_cmd.contains("--hold"));

    let stop_hook = &config["hooks"]["Stop"][0]["hooks"][0];
    assert_eq!(stop_hook["asyncRewake"], true);
    assert_eq!(stop_hook["timeout"], 3600);
    let stop_cmd = stop_hook["command"].as_str().unwrap();
    assert!(stop_cmd.contains("formation hook --provider claude --event stop --hold 3300"));

    let group = Group::new();
    link_formation(&group);
    let stop = fixture("stop", "receiver");
    let mut first = spawn_shipped_claude_hook(&group, "Stop", &stop);
    let first_pid = first.pid();
    first.until(
        "first claims the waiter lease",
        Duration::from_secs(5),
        || {
            (waiter_row(&group, "captain") == Some((1, Some("receiver".into()), Some(first_pid))))
                .then_some(())
        },
    );

    let duplicate = spawn_shipped_claude_hook(&group, "Stop", &stop);
    silent(&duplicate.wait_within(
        "duplicate exits without taking the lease",
        Duration::from_secs(5),
    ));
    assert!(first.is_alive());
    assert_eq!(
        waiter_row(&group, "captain"),
        Some((1, Some("receiver".into()), Some(first_pid)))
    );

    group.send("shipped-stop", "Wake via shipped Claude Stop.");
    let out = first.wait_within("first delivers the queued send", Duration::from_secs(5));
    let text = rendered("claude", "stop", &out);
    assert_eq!(text.matches("Wake via shipped Claude Stop.").count(), 1);
    assert_eq!(waiter_row(&group, "captain"), Some((1, None, None)));

    group.send("shipped-prompt", "Immediate prompt delivery.");
    let prompt_out = spawn_shipped_claude_hook(
        &group,
        "UserPromptSubmit",
        &fixture("user-prompt", "receiver"),
    )
    .wait_within("prompt delivers immediately", Duration::from_secs(5));
    let prompt_text = rendered("claude", "user-prompt", &prompt_out);
    assert_eq!(prompt_text.matches("Immediate prompt delivery.").count(), 1);
}

#[test]
fn claude_stop_keeps_one_live_waiter_across_repeated_turn_ends_and_independent_seats() {
    let group = Group::new();
    group.mail("second", &["join", "sergeant", "--group", "trial"]);
    let captain_stop = fixture("stop", "receiver");
    let sergeant_stop = fixture("stop", "second");
    let captain_prompt = fixture("user-prompt", "receiver");

    let mut captain_waiter = HookProcess::spawn(&group, "claude", "stop", 30, &captain_stop);
    let captain_pid = captain_waiter.pid();
    captain_waiter.until(
        "captain waiter claims the lease",
        Duration::from_secs(5),
        || {
            (waiter_row(&group, "captain") == Some((1, Some("receiver".into()), Some(captain_pid))))
                .then_some(())
        },
    );

    // Repeated turn ends and concurrent Stops exit immediately without replacing the live waiter.
    silent(&group.hook("claude", "user-prompt", &captain_prompt));
    let turn_two = HookProcess::spawn(&group, "claude", "stop", 30, &captain_stop);
    silent(&turn_two.wait_within("repeated turn end exits", Duration::from_secs(5)));
    let concurrent_a = HookProcess::spawn(&group, "claude", "stop", 30, &captain_stop);
    let concurrent_b = HookProcess::spawn(&group, "claude", "stop", 30, &captain_stop);
    silent(&concurrent_a.wait_within("first concurrent Stop exits", Duration::from_secs(5)));
    silent(&concurrent_b.wait_within("second concurrent Stop exits", Duration::from_secs(5)));
    assert!(captain_waiter.is_alive());
    assert_eq!(
        waiter_row(&group, "captain"),
        Some((1, Some("receiver".into()), Some(captain_pid)))
    );

    // An independent seat in the same group holds its own live waiter simultaneously.
    let mut sergeant_waiter = HookProcess::spawn(&group, "claude", "stop", 30, &sergeant_stop);
    let sergeant_pid = sergeant_waiter.pid();
    sergeant_waiter.until(
        "sergeant waiter claims the lease",
        Duration::from_secs(5),
        || {
            (waiter_row(&group, "sergeant") == Some((1, Some("second".into()), Some(sergeant_pid))))
                .then_some(())
        },
    );
    assert!(captain_waiter.is_alive());

    // UserPromptSubmit remains immediate and reads pending mail without displacing the Stop waiter.
    captain_waiter.freeze(&group.db());
    group.send("prompt-read", "Prompt hook takes this first.");
    let prompt_out = group.hook("claude", "user-prompt", &captain_prompt);
    assert_eq!(
        rendered("claude", "user-prompt", &prompt_out)
            .matches("Prompt hook takes this first.")
            .count(),
        1
    );

    // A later Stop seeing a live lease does not consume waiting mail.
    group.send("live-only", "Only the active waiter delivers this.");
    let blocked_stop = HookProcess::spawn(&group, "claude", "stop", 30, &captain_stop);
    silent(&blocked_stop.wait_within("Stop seeing a live lease exits", Duration::from_secs(5)));
    let history = group.mail("sender", &["sent", "--json"]);
    assert_eq!(history["messages"][0]["id"], "live-only");
    assert_eq!(history["messages"][0]["state"], "stored");
    assert_eq!(
        waiter_row(&group, "captain"),
        Some((1, Some("receiver".into()), Some(captain_pid)))
    );

    captain_waiter.signal(libc::SIGCONT);
    let captain_out = captain_waiter.wait_within(
        "captain waiter delivers after resume",
        Duration::from_secs(5),
    );
    let captain_text = rendered("claude", "stop", &captain_out);
    assert_eq!(
        captain_text
            .matches("Only the active waiter delivers this.")
            .count(),
        1
    );
    assert!(!captain_text.contains("Prompt hook takes this first."));
    assert_eq!(waiter_row(&group, "captain"), Some((1, None, None)));

    // Sergeant's waiter stayed live throughout and delivers sergeant's mail once.
    assert!(sergeant_waiter.is_alive());
    group.mail(
        "sender",
        &[
            "send",
            "sergeant",
            "--id",
            "sergeant-mail",
            "--body",
            "Independent seat wake.",
        ],
    );
    let sergeant_out =
        sergeant_waiter.wait_within("sergeant waiter delivers its mail", Duration::from_secs(5));
    let sergeant_text = rendered("claude", "stop", &sergeant_out);
    assert_eq!(sergeant_text.matches("Independent seat wake.").count(), 1);
    assert_eq!(waiter_row(&group, "sergeant"), Some((1, None, None)));
}

// A pure clock calculation exercises the late-start counterexample without load.
//
// Guards the hung-waiter incident behind the lease budget: Nextest kills a hung
// test at the slow-timeout cutoff, so each lease step caps its wait at the
// remaining budget and prints its step name first. Without this a stalled hook
// dies as a killed test with no step name.
#[test]
fn claude_stop_late_step_stays_inside_nextest_budget() {
    const POLICY: &str = "Nextest slow-timeout policy changed: the lease budget assumes \
        the 120 s kill (slow-timeout period 60s x terminate-after 2), so a hung waiter \
        fails with its step name instead of a killed test";
    let config = include_str!("../../../.config/nextest.toml");
    // A commented-out policy line must not satisfy the guard.
    let commented = concat!(
        "[profile.default]\n",
        "# slow-timeout = { period = \"60s\", terminate-after = 2 }",
    );
    assert!(effective_nextest_cutoff(commented).is_none(), "{POLICY}");
    let Some(cutoff) = effective_nextest_cutoff(config) else {
        panic!("{POLICY}");
    };
    assert_eq!(cutoff, Duration::from_secs(120), "{POLICY}");
    let elapsed = Duration::from_millis(98_100);
    let timeout = lease_remaining(elapsed, Duration::from_secs(30));
    assert_eq!(timeout, Duration::from_millis(1_900));
    assert!(
        elapsed + timeout < cutoff,
        "{POLICY}: {elapsed:?} + {timeout:?} must stay under {cutoff:?}"
    );
    assert_eq!(
        lease_remaining(Duration::from_secs(101), Duration::from_secs(30)),
        Duration::ZERO
    );
}

#[test]
#[expect(
    clippy::print_stderr,
    reason = "retain the setup step if the runner kills the test"
)]
fn claude_stop_releases_lease_on_ordinary_outcomes_and_recovers_after_process_loss() {
    let started = Instant::now();
    eprintln!("hook step: setting up group");
    let group = Group::new();
    let stop = fixture("stop", "receiver");

    // 1. Ordinary release on delivery.
    let mut first = HookProcess::spawn(&group, "claude", "stop", 30, &stop);
    let first_pid = first.pid();
    // The lease row appears only after the hook binary starts cold and claims
    // it. Cold starts can be slow, but all waits share the test budget.
    first.until(
        "first claims the waiter lease",
        lease_step_timeout(
            started,
            "first claims the waiter lease",
            Duration::from_secs(30),
        ),
        || {
            (waiter_row(&group, "captain") == Some((1, Some("receiver".into()), Some(first_pid))))
                .then_some(())
        },
    );
    group.send("ordinary-1", "Delivered normally.");
    // The waiter is already polling, so this only covers waking it on its
    // 500 ms poll and scheduling its exit under the parallel suite. 15 s
    // triples the flaked 5 s bound; `rendered` below still proves the outcome.
    assert!(
        rendered(
            "claude",
            "stop",
            &first.wait_within(
                "first delivers the send",
                lease_step_timeout(started, "first delivers the send", Duration::from_secs(15))
            )
        )
        .contains("Delivered normally.")
    );
    assert_eq!(waiter_row(&group, "captain"), Some((1, None, None)));

    // 2. Ordinary release on hold expiry.
    // The 1 s hold is deterministic; the 30 s covers the hook's cold start
    // before it, which is the part a loaded runner stretches.
    let second = HookProcess::spawn(&group, "claude", "stop", 1, &stop);
    silent(&second.wait_within(
        "second expires on its hold",
        lease_step_timeout(
            started,
            "second expires on its hold",
            Duration::from_secs(30),
        ),
    ));
    assert_eq!(waiter_row(&group, "captain"), Some((2, None, None)));

    // 3. Ordinary release on SIGTERM.
    let mut third = HookProcess::spawn(&group, "claude", "stop", 30, &stop);
    let third_pid = third.pid();
    // Same cold start as step 1: the lease row waits on exec and the claim.
    third.until(
        "third claims the waiter lease",
        lease_step_timeout(
            started,
            "third claims the waiter lease",
            Duration::from_secs(30),
        ),
        || {
            (waiter_row(&group, "captain") == Some((3, Some("receiver".into()), Some(third_pid))))
                .then_some(())
        },
    );
    third.signal(libc::SIGTERM);
    // SIGTERM only asks an already-running waiter to release on its next
    // 500 ms poll, so 15 s covers scheduling without hiding a hang past it.
    silent(&third.wait_within(
        "third releases on SIGTERM",
        lease_step_timeout(
            started,
            "third releases on SIGTERM",
            Duration::from_secs(15),
        ),
    ));
    assert_eq!(waiter_row(&group, "captain"), Some((3, None, None)));

    // 4. Process loss (SIGKILL) leaves lease until bounded expiry, then a successor takes over.
    let mut crashed = HookProcess::spawn(&group, "claude", "stop", 30, &stop);
    let crashed_pid = crashed.pid();
    // Same cold start as step 1.
    crashed.until(
        "crashed claims the waiter lease",
        lease_step_timeout(
            started,
            "crashed claims the waiter lease",
            Duration::from_secs(30),
        ),
        || {
            (waiter_row(&group, "captain") == Some((4, Some("receiver".into()), Some(crashed_pid))))
                .then_some(())
        },
    );
    crashed.kill();
    // SIGKILL leaves nothing to wait for: the child is already dead and this
    // only reaps it, so 5 s stands. Stretching it would cover no hook work.
    let crashed_out = crashed.wait_within(
        "crashed is reaped",
        lease_step_timeout(started, "crashed is reaped", Duration::from_secs(5)),
    );
    assert!(!crashed_out.status.success());
    assert_eq!(
        waiter_row(&group, "captain"),
        Some((4, Some("receiver".into()), Some(crashed_pid)))
    );

    // Before expiry, a new Stop sees the unexpired lease and does not take over.
    // This wait holds a full cold start with no earlier acquisition to absorb
    // it, so it takes the 30 s start-up bound like the acquisitions above.
    let before_expiry = HookProcess::spawn(&group, "claude", "stop", 30, &stop);
    silent(&before_expiry.wait_within(
        "unexpired lease turns the new Stop away",
        lease_step_timeout(
            started,
            "unexpired lease turns the new Stop away",
            Duration::from_secs(30),
        ),
    ));
    assert_eq!(
        waiter_row(&group, "captain"),
        Some((4, Some("receiver".into()), Some(crashed_pid)))
    );

    // Expire the abandoned lease deterministically and verify clean takeover.
    run_group_sql(
        &group,
        "UPDATE group_hook_waiter SET expires_at = 1 WHERE seat = 'captain';",
    );
    let mut successor = HookProcess::spawn(&group, "claude", "stop", 30, &stop);
    let successor_pid = successor.pid();
    // Same cold start as step 1.
    successor.until(
        "successor claims the waiter lease",
        lease_step_timeout(
            started,
            "successor claims the waiter lease",
            Duration::from_secs(30),
        ),
        || {
            (waiter_row(&group, "captain")
                == Some((5, Some("receiver".into()), Some(successor_pid))))
            .then_some(())
        },
    );
    group.send("after-crash", "Delivered by successor.");
    // The successor is already polling, so 15 s covers the wake and exit as
    // in step 1; the match count below still proves the delivery.
    let out = successor.wait_within(
        "successor delivers the send",
        lease_step_timeout(
            started,
            "successor delivers the send",
            Duration::from_secs(15),
        ),
    );
    assert_eq!(
        rendered("claude", "stop", &out)
            .matches("Delivered by successor.")
            .count(),
        1
    );
    assert_eq!(waiter_row(&group, "captain"), Some((5, None, None)));
}

/// Start a Stop hook that waits, and return once it holds its seat's waiter lease.
fn waiting_hook(group: &Group, seat: &str, session: &str) -> HookProcess {
    let mut hook = HookProcess::spawn(group, "claude", "stop", 90, &fixture("stop", session));
    let pid = hook.pid();
    hook.until("claims the waiter lease", Duration::from_secs(15), || {
        waiter_row(group, seat)
            .is_some_and(|row| row.2 == Some(pid))
            .then_some(())
    });
    hook
}

/// The live reader's process in the `trial` group, and how many standbys wait behind it.
fn watch_reader(group: &Group) -> (Option<u64>, usize) {
    let list = watch(group, "sender", &["list", "--json"]);
    let list: Value = serde_json::from_slice(&list.stdout).unwrap();
    (
        list["reader"]["active"]["pid"].as_u64(),
        list["reader"]["standbys"].as_array().unwrap().len(),
    )
}

fn watch(group: &Group, session: &str, args: &[&str]) -> Output {
    let mut cmd = group.command();
    cmd.env("CODEX_THREAD_ID", session).arg("watch").args(args);
    let out = SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
    assert!(out.status.success(), "{out:?}");
    out
}

/// The group's reader becomes process `pid`; a waiting hook looks every 15 seconds.
fn until_reader(group: &Group, pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while watch_reader(group).0 != Some(u64::from(pid)) {
        assert!(Instant::now() < deadline, "{:?}", watch_reader(group));
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// With no reader, one waiting hook reads the watches and mails each item once. Another takes over
/// when it is stopped or killed, `watch run` stays the normal reader, and `watch stop` is kept.
#[test]
fn a_waiting_claude_hook_reads_the_watches_while_nobody_else_does() {
    let mut group = Group::new();
    group.fast_clock = true;
    group.mail("second", &["join", "sergeant", "--group", "trial"]);
    group.mail("third", &["join", "other", "--group", "trial"]);
    let item = "printf 'one\\tRed build\\n'";
    let add = ["add", "ci", "--to", "chief", "--every", "10", "--", item];
    watch(&group, "receiver", &add);
    watch(
        &group,
        "second",
        &["add", "own", "--every", "600", "--", "true"],
    );
    let mailed = || {
        let inbox = group.mail("sender", &["inbox"]);
        let messages = inbox["messages"].as_array().unwrap().clone();
        messages.len()
    };

    // A seat with no watch of its own never reads.
    let bystander = waiting_hook(&group, "other", "third");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(watch_reader(&group), (None, 0));

    let first = waiting_hook(&group, "captain", "receiver");
    until_reader(&group, first.pid());
    let second = waiting_hook(&group, "sergeant", "second");
    let deadline = Instant::now() + Duration::from_secs(15);
    while mailed() == 0 {
        assert!(Instant::now() < deadline, "the item was not mailed");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(watch_reader(&group), (Some(first.pid().into()), 0));

    // Stopped: it gives the lease back at once, and the other waiting hook reads on.
    first.signal(libc::SIGTERM);
    silent(&first.wait_within("ends on SIGTERM", Duration::from_secs(5)));
    assert_eq!(watch_reader(&group).0, None);
    until_reader(&group, second.pid());

    // `watch run` stands by, and takes over when the hook is killed and its lease has run out.
    let mut run = group.command();
    run.env("CODEX_THREAD_ID", "sender").args(["watch", "run"]);
    let run = SpawnedChild::spawn(&mut run);
    let deadline = Instant::now() + Duration::from_secs(10);
    while watch_reader(&group).1 == 0 {
        assert!(Instant::now() < deadline, "watch run did not stand by");
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut second = second;
    second.kill();
    second.wait_within("is reaped", Duration::from_secs(5));
    run_group_sql(
        &group,
        "UPDATE group_watch_participant SET expires_at = 1
          WHERE id = (SELECT reader_id FROM group_watch_reader);",
    );
    until_reader(&group, run.pid());

    // A deliberate stop is kept: a hook that starts to wait does not read.
    watch(&group, "sender", &["stop"]);
    assert!(run.wait_within(Duration::from_secs(20)).status.success());
    let mut after = waiting_hook(&group, "captain", "receiver");
    std::thread::sleep(Duration::from_secs(1));
    assert!(after.is_alive());
    assert_eq!(watch_reader(&group), (None, 0));

    assert_eq!(mailed(), 1, "a change of reader mails nothing twice");
    drop(bystander);
}

/// The reader lease of a seat's own waiting hook does not keep the seat in the group, and a hook
/// ends with the process that started it.
#[test]
fn a_reading_hook_ends_with_its_seat_and_with_its_chat() {
    let group = Group::new();
    let add = ["add", "ci", "--to", "chief", "--", "true"];
    watch(&group, "receiver", &add);
    let hook = waiting_hook(&group, "captain", "receiver");
    until_reader(&group, hook.pid());
    group.mail("receiver", &["leave"]);
    silent(&hook.wait_within("ends when its seat leaves", Duration::from_secs(5)));

    group.mail("receiver", &["join", "captain", "--group", "trial"]);
    // The hook runs as the child of a process that then ends, as a chat's does.
    let input = group.root.path().join("stop.json");
    std::fs::write(&input, fixture("stop", "receiver").to_string()).unwrap();
    let program = group.command().get_program().to_owned();
    let mut chat = group.root.command("sh");
    chat.env("FORMATION_HOME", group.root.path())
        .args([
            "-c",
            "\"$1\" hook --provider claude --event stop --hold 90 <\"$2\" >/dev/null 2>&1 & \
             read -r _",
            "chat",
        ])
        .arg(program)
        .arg(&input);
    let mut chat = SpawnedChild::spawn_with_stdin(&mut chat, Stdio::piped());
    let deadline = Instant::now() + Duration::from_secs(15);
    while watch_reader(&group).0.is_none() {
        assert!(Instant::now() < deadline, "the hook did not read");
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(chat.child_mut().stdin.take());
    chat.wait_within(Duration::from_secs(5));
    let deadline = Instant::now() + Duration::from_secs(10);
    while watch_reader(&group).0.is_some()
        || waiter_row(&group, "captain").is_some_and(|row| row.1.is_some())
    {
        assert!(
            Instant::now() < deadline,
            "the hook outlived its chat: {:?}, {:?}",
            watch_reader(&group),
            waiter_row(&group, "captain")
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A newer build's upgrade ends a live wait with one turn, and only once the lease that this
/// build can no longer release has run out: the next hook would exit silently before that.
/// A hook that starts on the newer database wakes nobody.
#[test]
fn an_upgrade_under_a_live_waiter_wakes_the_session_once_its_lease_is_free() {
    let started = Instant::now();
    let mut group = Group::new();
    group.fast_clock = true;
    group.mail("other-receiver", &["join", "sergeant", "--group", "trial"]);
    let stop = fixture("stop", "receiver");
    let claimed = |seat: &str, token: i64, session: &str, pid: u32| {
        (waiter_row(&group, seat) == Some((token, Some(session.into()), Some(pid)))).then_some(())
    };
    let step = |name, limit| lease_step_timeout(started, name, Duration::from_secs(limit));

    let mut waiter = HookProcess::spawn(&group, "claude", "stop", 90, &stop);
    let pid = waiter.pid();
    waiter.until("claims the lease", step("claims the lease", 15), || {
        claimed("captain", 1, "receiver", pid)
    });
    let other = fixture("stop", "other-receiver");
    let mut closed = HookProcess::spawn(&group, "claude", "stop", 90, &other);
    let closed_pid = closed.pid();
    closed.until("other claims", step("other claims", 15), || {
        claimed("sergeant", 1, "other-receiver", closed_pid)
    });

    let store = formation_store::HomeStore::open(group.root.path()).unwrap();
    let version = store.read().unwrap().info().unwrap().schema_version;
    drop(store);
    run_group_sql(&group, "PRAGMA user_version = 999;");

    // An installed build that is still too old reports the error and wakes nobody.
    let first_read = group.hook("claude", "stop", &stop);
    assert_eq!(first_read.status.code(), Some(1), "{first_read:?}");
    let error: Value = serde_json::from_slice(&first_read.stderr).unwrap();
    assert_eq!(error["code"], "mail_database", "{error}");

    // A session that closes meanwhile takes no turn. Its waiter saw the upgrade, so it makes
    // no further write: it leaves its lease even where the database would take the release.
    std::thread::sleep(Duration::from_secs(1));
    assert!(closed.is_alive());
    run_group_sql(&group, &format!("PRAGMA user_version = {version};"));
    closed.signal(libc::SIGTERM);
    silent(&closed.wait_within("other ends on SIGTERM", step("other ends on SIGTERM", 15)));
    assert!(claimed("sergeant", 1, "other-receiver", closed_pid).is_some());

    let out = waiter.wait_within("wakes the session", step("wakes the session", 60));
    assert_eq!(
        rendered("claude", "stop", &out),
        "Formation was updated while this session waited for mail. \
         Mail may be waiting; the hook that runs when this turn ends delivers it."
    );

    // The installed build reads the database: its hook waits at once and delivers.
    let mut next = HookProcess::spawn(&group, "claude", "stop", 30, &stop);
    let next_pid = next.pid();
    next.until("next hook claims", step("next hook claims", 15), || {
        claimed("captain", 2, "receiver", next_pid)
    });
    group.send("after-update", "Sent after the update.");
    let out = next.wait_within("next hook delivers", step("next hook delivers", 15));
    assert!(rendered("claude", "stop", &out).contains("Sent after the update."));
}

/// A waiter that finds its seat gone releases its lease and ends. An upgrade that lands
/// between that finding and the release must not turn the silent exit into a wake.
#[test]
fn an_upgrade_during_the_release_of_a_lost_seat_wakes_nobody() {
    let started = Instant::now();
    let group = Group::new();
    let stop = fixture("stop", "receiver");
    let step = |name, limit| lease_step_timeout(started, name, Duration::from_secs(limit));

    let mut waiter = HookProcess::spawn(&group, "claude", "stop", 90, &stop);
    let pid = waiter.pid();
    waiter.until("claims the lease", step("claims the lease", 15), || {
        (waiter_row(&group, "captain") == Some((1, Some("receiver".into()), Some(pid))))
            .then_some(())
    });
    waiter.freeze(&group.db());
    group.mail("receiver", &["leave"]);
    let upgrade = Peer::upgrading(&group);
    waiter.signal(libc::SIGCONT);
    // Several polls, so the waiter reads the lost route and waits for the write lock.
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        waiter.is_alive(),
        "the release did not wait for the upgrade"
    );
    upgrade.release();

    // The wait is for a wake that would start when the lease has run out.
    silent(&waiter.wait_within("ends silently", step("ends silently", 60)));
}

#[test]
fn freezing_a_waiter_does_not_count_an_independent_readers_lock_as_the_waiters() {
    let group = Group::new();
    let db = group.db();
    let stop = fixture("stop", "receiver");
    let mut waiter = HookProcess::spawn(&group, "claude", "stop", 30, &stop);
    let pid = waiter.pid();
    waiter.until("waiter claims the lease", Duration::from_secs(5), || {
        (waiter_row(&group, "captain") == Some((1, Some("receiver".into()), Some(pid))))
            .then_some(())
    });

    // A reader's lock delays the stop, and the waiter keeps running until it is gone.
    let reader = Peer::reading(&group);
    let mut contended = false;
    waiter.freeze_after(&db, PAUSE_DEADLINE, || {
        assert_eq!(pending_change(pid), None, "the waiter stopped or exited");
        reader.release();
        contended = true;
    });
    assert!(contended, "the reader's lock did not delay the stop");

    // A reader that arrives later locks the database, and the stopped waiter does not.
    let reader = Peer::reading(&group);
    assert_eq!(lock_owner(&db), Some(reader.pid()));
    reader.release();
    assert_eq!(lock_owner(&db), None);

    group.send("after-readers", "Delivered after the readers.");
    waiter.signal(libc::SIGCONT);
    let out = waiter.wait_within("waiter delivers after resume", Duration::from_secs(5));
    assert_eq!(
        rendered("claude", "stop", &out)
            .matches("Delivered after the readers.")
            .count(),
        1
    );
}

#[test]
fn a_pause_that_cannot_complete_fails_at_its_deadline() {
    fn failure(pause: impl FnOnce()) -> String {
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(pause)).unwrap_err();
        *payload.downcast::<String>().unwrap()
    }

    fn assert_reaped(pid: libc::pid_t) {
        let mut status = 0;
        // SAFETY: `status` outlives the call.
        assert_eq!(
            unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) },
            -1
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }

    // A reader that exits before it stops reports how: this database has no table to read.
    let empty = Group {
        fast_clock: false,
        root: TempRoot::new("FORMATION").unwrap(),
    };
    let text = failure(|| drop(Peer::reading(&empty)));
    assert!(
        text.contains("exited before it stopped: exit status: 1"),
        "{text}"
    );

    // The owner reaps that exit and keeps the status, so it has no PID left to signal.
    let mut cmd = empty.root.command("sh");
    cmd.args(["-c", "exit 7"]);
    let mut exited = SpawnedChild::spawn(&mut cmd);
    let text = failure(|| await_stop(exited.child_mut(), PAUSE_DEADLINE));
    assert!(text.contains("exit status: 7"), "{text}");
    let status = exited.child_mut().try_wait().unwrap().unwrap();
    assert_eq!(status.code(), Some(7));

    let group = Group::new();
    let db = group.db();
    let reader = Peer::reading(&group);
    // A child that never opens the database leaves the reader as its only lock holder.
    let mut cmd = group.root.command("sleep");
    cmd.arg("60");
    let mut paused = HookProcess::spawn_command(&mut cmd, group.root.path(), &json!({}));
    let pid = libc::pid_t::try_from(paused.pid()).unwrap();

    // Nothing signals the child, so no stop is acknowledged.
    let child = paused.child_mut();
    let text = failure(|| await_stop(child, Duration::from_millis(100)));
    assert!(text.contains("did not stop within"), "{text}");
    assert!(paused.is_alive());

    // The reader stays stopped, so its lock outlasts the deadline.
    let text = failure(move || paused.freeze_after(&db, Duration::from_millis(100), || {}));
    let holder = format!("held by process Some({})", reader.pid());
    assert!(text.contains(&holder), "{text}");

    // Unwinding killed and reaped the child.
    assert_reaped(pid);

    // An assertion that fails while the reader is stopped cleans it up too.
    let (pid, db) = (reader.pid(), group.db());
    let text = failure(move || {
        let _reader = reader;
        assert_eq!(lock_owner(&db), None, "the stopped reader holds its lock");
    });
    assert!(text.contains("the stopped reader holds its lock"), "{text}");
    assert_reaped(pid);
}

#[test]
fn stale_claude_waiter_cannot_displace_successor_or_consume_mail_after_expiry_or_rebind() {
    let group = Group::new();
    let original_stop = fixture("stop", "receiver");

    // Part A: stale waiter resumes after expiry and successor takeover.
    let mut stale = HookProcess::spawn(&group, "claude", "stop", 30, &original_stop);
    let stale_pid = stale.pid();
    stale.until(
        "stale waiter claims the lease",
        Duration::from_secs(5),
        || {
            (waiter_row(&group, "captain") == Some((1, Some("receiver".into()), Some(stale_pid))))
                .then_some(())
        },
    );
    stale.freeze(&group.db());
    run_group_sql(
        &group,
        "UPDATE group_hook_waiter SET expires_at = 1 WHERE seat = 'captain';",
    );

    let mut successor = HookProcess::spawn(&group, "claude", "stop", 30, &original_stop);
    let successor_pid = successor.pid();
    successor.until(
        "successor claims the lease after expiry",
        Duration::from_secs(5),
        || {
            (waiter_row(&group, "captain")
                == Some((2, Some("receiver".into()), Some(successor_pid))))
            .then_some(())
        },
    );
    successor.freeze(&group.db());
    group.send("takeover-mail", "Only the live successor may deliver.");

    // Resumed stale waiter must exit silently without consuming mail or releasing token 2.
    stale.signal(libc::SIGCONT);
    silent(&stale.wait_within(
        "resumed stale waiter exits silently",
        Duration::from_secs(5),
    ));
    assert_eq!(
        waiter_row(&group, "captain"),
        Some((2, Some("receiver".into()), Some(successor_pid)))
    );
    assert_eq!(
        group.mail("sender", &["sent", "--json"])["messages"][0]["state"],
        "stored"
    );

    successor.signal(libc::SIGCONT);
    let successor_out = successor.wait_within(
        "successor delivers the takeover mail",
        Duration::from_secs(5),
    );
    assert_eq!(
        rendered("claude", "stop", &successor_out)
            .matches("Only the live successor may deliver.")
            .count(),
        1
    );
    assert_eq!(waiter_row(&group, "captain"), Some((2, None, None)));

    // Part B: stale waiter resumes after seat rebinding to a replacement session.
    let mut old_session_waiter = HookProcess::spawn(&group, "claude", "stop", 30, &original_stop);
    let old_pid = old_session_waiter.pid();
    old_session_waiter.until(
        "old-session waiter claims the lease",
        Duration::from_secs(5),
        || {
            (waiter_row(&group, "captain") == Some((3, Some("receiver".into()), Some(old_pid))))
                .then_some(())
        },
    );
    old_session_waiter.freeze(&group.db());

    group.mail("replacement", &["join", "captain", "--group", "trial"]);
    let replacement_stop = fixture("stop", "replacement");
    let mut new_session_waiter =
        HookProcess::spawn(&group, "claude", "stop", 30, &replacement_stop);
    let new_pid = new_session_waiter.pid();
    new_session_waiter.until(
        "rebound waiter claims the lease",
        Duration::from_secs(5),
        || {
            (waiter_row(&group, "captain") == Some((4, Some("replacement".into()), Some(new_pid))))
                .then_some(())
        },
    );
    new_session_waiter.freeze(&group.db());
    group.send("rebind-mail", "Only the rebound session may deliver.");

    // Resumed old-session waiter must exit silently without consuming mail or displacing token 4.
    old_session_waiter.signal(libc::SIGCONT);
    silent(&old_session_waiter.wait_within(
        "resumed old-session waiter exits silently",
        Duration::from_secs(5),
    ));
    assert_eq!(
        waiter_row(&group, "captain"),
        Some((4, Some("replacement".into()), Some(new_pid)))
    );
    assert_eq!(
        group.mail("sender", &["sent", "--json"])["messages"][0]["state"],
        "stored"
    );

    new_session_waiter.signal(libc::SIGCONT);
    let rebound_out =
        new_session_waiter.wait_within("rebound waiter delivers its mail", Duration::from_secs(5));
    assert_eq!(
        rendered("claude", "stop", &rebound_out)
            .matches("Only the rebound session may deliver.")
            .count(),
        1
    );
    assert_eq!(waiter_row(&group, "captain"), Some((4, None, None)));
}

#[test]
fn send_between_waiter_release_and_next_claim_remains_available() {
    let group = Group::new();
    let stop = fixture("stop", "receiver");

    // Inject mail at the exact moment a waiter releases its lease on expiry.
    run_group_sql(
        &group,
        "INSERT OR IGNORE INTO group_sequence(group_id) VALUES('trial');
         CREATE TRIGGER send_on_waiter_release AFTER UPDATE OF session_id ON group_hook_waiter
         WHEN OLD.session_id IS NOT NULL AND NEW.session_id IS NULL
              AND NEW.seat = 'captain' AND NOT EXISTS (SELECT 1 FROM group_message)
         BEGIN
            UPDATE group_sequence SET last_receipt = last_receipt + 1 WHERE group_id = 'trial';
            INSERT INTO group_message(group_id, receipt, sender, recipient, id, body, ack, sent)
            SELECT group_id, last_receipt, 'chief', 'captain', 'at-release',
                'Arrived right at release.', 0, 100
            FROM group_sequence WHERE group_id = 'trial';
         END;",
    );

    let expiring = HookProcess::spawn(&group, "claude", "stop", 1, &stop);
    silent(&expiring.wait_within(
        "expiring waiter releases at the hold",
        Duration::from_secs(5),
    ));
    assert_eq!(waiter_row(&group, "captain"), Some((1, None, None)));
    let history = group.mail("sender", &["sent", "--json"]);
    assert_eq!(history["messages"][0]["id"], "at-release");
    assert_eq!(history["messages"][0]["state"], "stored");

    // The next positive-duration Claude Stop claims, delivers once, and releases immediately.
    let next = HookProcess::spawn(&group, "claude", "stop", 5, &stop);
    let out = next.wait_within("next waiter delivers at release", Duration::from_secs(5));
    assert_eq!(
        rendered("claude", "stop", &out)
            .matches("Arrived right at release.")
            .count(),
        1
    );
    assert_eq!(waiter_row(&group, "captain"), Some((2, None, None)));
}
