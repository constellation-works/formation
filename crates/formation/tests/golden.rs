//! Public command contracts exercised through the built executable.
#![allow(
    clippy::unwrap_used,
    reason = "failed integration fixtures should panic"
)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use cw_testkit::{Goldens, TempRoot, redact_timestamps};
use std::io::Write;
use std::process::{Output, Stdio};
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

use support::SpawnedChild;

const EXAMPLE: &[u8] = include_bytes!("../../../examples/roster.json");

const HUMAN: [(&str, &str); 1] = [("FORMATION_FORMAT", "human")];

/// Wider than a 120-column recent row, with a wide character before the cut.
const LONG_BODY: &str = concat!(
    "Long bodies keep their opening words 界 then a marker, ",
    "and the receipt stays at the end of the row.",
);

/// The pseudo-terminal width for the narrow status snapshot.
const TERMINAL_COLUMNS: u16 = 60;

fn run(args: &[&str], input: &[u8]) -> Output {
    let root = TempRoot::new("FORMATION").unwrap();
    let mut child = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !args.iter().any(|arg| matches!(*arg, "-h" | "--help")) {
        child.stdin.take().unwrap().write_all(input).unwrap();
    }
    child.wait_with_output().unwrap()
}

#[test]
fn help_and_roster_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    for (name, args) in [
        ("help/root.txt", vec!["--help"]),
        ("help/status.txt", vec!["status", "--help"]),
        ("help/mail.txt", vec!["mail", "--help"]),
        ("help/mail-join.txt", vec!["mail", "join", "--help"]),
        ("help/mail-who.txt", vec!["mail", "who", "--help"]),
        ("help/mail-send.txt", vec!["mail", "send", "--help"]),
        ("help/mail-inbox.txt", vec!["mail", "inbox", "--help"]),
        ("help/mail-sent.txt", vec!["mail", "sent", "--help"]),
        ("help/mail-log.txt", vec!["mail", "log", "--help"]),
        ("help/mail-show.txt", vec!["mail", "show", "--help"]),
        ("help/mail-ack.txt", vec!["mail", "ack", "--help"]),
        ("help/hook.txt", vec!["hook", "--help"]),
        ("help/roster.txt", vec!["roster", "--help"]),
        ("help/roster-check.txt", vec!["roster", "check", "--help"]),
        ("help/roster-apply.txt", vec!["roster", "apply", "--help"]),
        ("help/roster-show.txt", vec!["roster", "show", "--help"]),
        ("help/roster-list.txt", vec!["roster", "list", "--help"]),
        ("help/roster-close.txt", vec!["roster", "close", "--help"]),
        ("help/watch.txt", vec!["watch", "--help"]),
        ("help/watch-add.txt", vec!["watch", "add", "--help"]),
        ("help/watch-remove.txt", vec!["watch", "remove", "--help"]),
        ("help/watch-pause.txt", vec!["watch", "pause", "--help"]),
        ("help/watch-resume.txt", vec!["watch", "resume", "--help"]),
        ("help/watch-list.txt", vec!["watch", "list", "--help"]),
        ("help/watch-run.txt", vec!["watch", "run", "--help"]),
        ("help/watch-stop.txt", vec!["watch", "stop", "--help"]),
        ("help/watch-check.txt", vec!["watch", "check", "--help"]),
        ("help/watch-wait.txt", vec!["watch", "wait", "--help"]),
        ("help/grant.txt", vec!["grant", "--help"]),
        ("help/grant-add.txt", vec!["grant", "add", "--help"]),
        (
            "help/grant-withhold.txt",
            vec!["grant", "withhold", "--help"],
        ),
        ("help/grant-revoke.txt", vec!["grant", "revoke", "--help"]),
        ("help/grant-load.txt", vec!["grant", "load", "--help"]),
        ("help/grant-list.txt", vec!["grant", "list", "--help"]),
        ("help/grant-check.txt", vec!["grant", "check", "--help"]),
        ("help/request.txt", vec!["request", "--help"]),
        ("help/request-open.txt", vec!["request", "open", "--help"]),
        (
            "help/request-advise.txt",
            vec!["request", "advise", "--help"],
        ),
        (
            "help/request-settle.txt",
            vec!["request", "settle", "--help"],
        ),
        (
            "help/request-reopen.txt",
            vec!["request", "reopen", "--help"],
        ),
        ("help/request-carry.txt", vec!["request", "carry", "--help"]),
        ("help/request-pass.txt", vec!["request", "pass", "--help"]),
        ("help/request-list.txt", vec!["request", "list", "--help"]),
        ("help/request-show.txt", vec!["request", "show", "--help"]),
        ("output/roster.txt", vec!["roster", "check"]),
        ("output/roster.json", vec!["roster", "check", "--json"]),
    ] {
        let result = run(&args, EXAMPLE);
        assert!(result.status.success(), "{:?}", result.stderr);
        assert!(result.stderr.is_empty());
        goldens
            .check(name, std::str::from_utf8(&result.stdout).unwrap())
            .unwrap();
    }
}

/// Run `formation <args>` against a shared room from a fixed working directory.
fn in_room(root: &TempRoot, cwd: &std::path::Path, args: &[&str]) -> String {
    let result = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

/// Like `in_room`, with environment variables set and the command's whole result returned.
fn in_room_env(
    root: &TempRoot,
    cwd: &std::path::Path,
    env: &[(&str, &str)],
    args: &[&str],
) -> Output {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.args(args).current_dir(cwd);
    for (name, value) in env {
        cmd.env(name, value);
    }
    cmd.output().unwrap()
}

#[test]
fn mail_who_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap().to_owned();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["captain", "chief"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", &room]);
    }
    in_room(
        &root,
        &cwd,
        &[
            "mail", "send", "captain", "--room", &room, "--as", "chief", "--id", "who-1", "--body",
            "pending",
        ],
    );
    let who = in_room(
        &root,
        &cwd,
        &["mail", "who", "--room", &room, "--as", "chief"],
    );
    goldens
        .check("output/mail-who.json", &redact_timestamps(&who))
        .unwrap();
    let human = in_room_env(
        &root,
        &cwd,
        &HUMAN,
        &["mail", "who", "--room", &room, "--as", "chief"],
    );
    assert!(human.status.success());
    assert!(human.stderr.is_empty());
    goldens
        .check(
            "output/mail-who.txt",
            &redact_short_times(std::str::from_utf8(&human.stdout).unwrap()),
        )
        .unwrap();
}

#[test]
fn mail_inbox_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap().to_owned();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["captain", "chief"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", &room]);
    }
    for (id, body) in [("in-1", "CI finished"), ("in-2", "first line\nsecond line")] {
        in_room(
            &root,
            &cwd,
            &[
                "mail", "send", "captain", "--room", &room, "--as", "chief", "--id", id, "--body",
                body,
            ],
        );
    }
    let inbox = ["mail", "inbox", "--room", &room, "--as", "captain"];
    let json = in_room(&root, &cwd, &inbox);
    goldens
        .check("output/mail-inbox.json", &redact_timestamps(&json))
        .unwrap();
    let human = in_room_env(&root, &cwd, &HUMAN, &inbox);
    assert!(human.status.success());
    assert!(human.stderr.is_empty());
    goldens
        .check(
            "output/mail-inbox.txt",
            &redact_short_times(std::str::from_utf8(&human.stdout).unwrap()),
        )
        .unwrap();
}

#[cfg(unix)]
#[test]
fn mail_sent_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap().to_owned();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["captain", "chief"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", &room]);
    }
    for (id, body) in [("sent-1", "CI finished"), ("sent-2", "second line")] {
        in_room(
            &root,
            &cwd,
            &[
                "mail", "send", "captain", "--room", &room, "--as", "chief", "--id", id, "--body",
                body,
            ],
        );
    }
    let sent = ["mail", "sent", "--room", &room, "--as", "chief"];
    // JSON and the piped tab-separated rows are the contract scripts read.
    let mut json = sent.to_vec();
    json.push("--json");
    goldens
        .check(
            "output/mail-sent.json",
            &redact_timestamps(&in_room(&root, &cwd, &json)),
        )
        .unwrap();
    goldens
        .check(
            "output/mail-sent-piped.txt",
            &redact_timestamps(&in_room(&root, &cwd, &sent)),
        )
        .unwrap();
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd).args(sent);
    let human = support::on_terminal(cmd);
    assert!(human.status.success(), "{}", human.stderr);
    assert!(human.stderr.is_empty());
    goldens
        .check("output/mail-sent.txt", &redact_short_times(&human.stdout))
        .unwrap();
}

#[test]
fn mail_room_required_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for (name, env, args) in [
        (
            "output/mail-room-required.json",
            &[][..],
            &["mail", "who"][..],
        ),
        (
            "output/mail-room-required.txt",
            &HUMAN[..],
            &["mail", "who"][..],
        ),
        (
            "output/mail-room-required.json",
            &HUMAN[..],
            &["mail", "who", "--json"][..],
        ),
    ] {
        let result = in_room_env(&root, &cwd, env, args);
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        goldens
            .check(name, std::str::from_utf8(&result.stderr).unwrap())
            .unwrap();
    }
}

#[test]
fn watch_list_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap().to_owned();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let run_in_room = |args: &[&str]| in_room(&root, &cwd, args);

    for seat in ["orbit-0-capt", "scribe-0-capt"] {
        run_in_room(&["mail", "join", seat, "--room", &room]);
    }
    let watch = |seat: &str, args: &[&str]| {
        let mut full = vec!["watch", "--room", &room, "--as", seat];
        full.extend_from_slice(args);
        run_in_room(&full)
    };
    watch(
        "orbit-0-capt",
        &["add", "attention", "--", "./attention-read.sh", "orbit"],
    );
    watch(
        "orbit-0-capt",
        &[
            "add",
            "ci",
            "--every",
            "300",
            "--",
            "./ci-read.sh",
            "owner/name",
            "main",
        ],
    );
    watch(
        "scribe-0-capt",
        &[
            "add",
            "ci",
            "--every",
            "300",
            "--",
            "./ci-read.sh",
            "owner/name",
            "main",
        ],
    );
    watch(
        "scribe-0-capt",
        &[
            "add",
            "release",
            "--to",
            "orbit-0-capt",
            "--every",
            "60",
            "--",
            "./release-read.sh",
        ],
    );
    watch(
        "orbit-0-capt",
        &["pause", "release", "--to", "orbit-0-capt"],
    );

    let normalize = |text: String| {
        redact_short_times(&redact_timestamps(&text)).replace(cwd.to_str().unwrap(), "<cwd>")
    };
    goldens
        .check(
            "output/watch-list.txt",
            &normalize(watch("scribe-0-capt", &["list"])),
        )
        .unwrap();
    #[cfg(unix)]
    for columns in [120, 200] {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .current_dir(&cwd)
            .args(["watch", "--room", &room, "--as", "scribe-0-capt", "list"]);
        command.env("NO_COLOR", "1").env_remove("COLUMNS");
        let output = support::on_terminal_sized(command, columns);
        assert!(output.status.success(), "{}", output.stderr);
        assert_table_width(&output.stdout, columns as usize, 6);
    }
    goldens
        .check(
            "output/watch-list.json",
            &redact_timestamps(
                &watch("scribe-0-capt", &["list", "--json"])
                    .replace(cwd.to_str().unwrap(), "<cwd>"),
            ),
        )
        .unwrap();
}

#[test]
fn watch_reader_list_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["alpha", "beta"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", room]);
    }
    let watch = |args: &[&str]| {
        let mut full = vec!["watch", "--room", room, "--as", "alpha"];
        full.extend_from_slice(args);
        in_room(&root, &cwd, &full)
    };
    watch(&["add", "sample", "--", "true"]);

    let start = |seat: &str| {
        SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&cwd)
                .args(["watch", "run", "--room", room, "--as", seat]),
        )
    };
    let mut reader = start("alpha");
    reader.until(Duration::from_secs(5), || {
        let document: serde_json::Value =
            serde_json::from_str(&watch(&["list", "--json"])).unwrap();
        (document["watches"][0]["last_result"] == "ok, 0 items").then_some(())
    });
    let mut standby = start("beta");
    let pid = standby.pid();
    let live_json = standby.until(Duration::from_secs(5), || {
        let json = watch(&["list", "--json"]);
        let document: serde_json::Value = serde_json::from_str(&json).unwrap();
        (document["reader"]["standbys"][0]["pid"] == pid).then_some(json)
    });
    let normalize = |text: String| {
        let mut text = redact_timestamps(&text).replace(cwd.to_str().unwrap(), "<cwd>");
        for (pid, fixed) in [(reader.pid(), 1), (standby.pid(), 2)] {
            text = text
                .replace(&format!("pid {pid},"), &format!("pid {fixed},"))
                .replace(&format!("\"pid\":{pid},"), &format!("\"pid\":{fixed},"));
        }
        text
    };
    goldens
        .check("output/watch-list-live.json", &normalize(live_json))
        .unwrap();
    goldens
        .check(
            "output/watch-list-live.txt",
            &redact_short_times(&normalize(watch(&["list"]))),
        )
        .unwrap();

    watch(&["stop"]);
    assert!(reader.wait_within(Duration::from_secs(5)).status.success());
    assert!(standby.wait_within(Duration::from_secs(5)).status.success());
    let stopped =
        |args: &[&str]| redact_timestamps(&watch(args)).replace(cwd.to_str().unwrap(), "<cwd>");
    goldens
        .check(
            "output/watch-list-stopped.json",
            &stopped(&["list", "--json"]),
        )
        .unwrap();
    goldens
        .check(
            "output/watch-list-stopped.txt",
            &redact_short_times(&stopped(&["list"])),
        )
        .unwrap();
}

#[test]
fn invalid_drafts_fail_before_reporting_success() {
    let roster: serde_json::Value = serde_json::from_slice(EXAMPLE).unwrap();
    for (pointer, replacement, diagnostic) in [
        ("/version", serde_json::json!(3), "version"),
        ("/seats/1/name", serde_json::json!("chief"), "unique"),
        ("/seats/2/workspace", serde_json::Value::Null, "workspace"),
        ("/routes/0/to", serde_json::json!("missing"), "unknown seat"),
        ("/routes/0/to", serde_json::json!("chief"), "distinct"),
        (
            "/seats/0/role",
            serde_json::json!("operator-command"),
            "invalid roster JSON",
        ),
    ] {
        let mut broken = roster.clone();
        *broken.pointer_mut(pointer).unwrap() = replacement;
        let result = run(&["roster", "check"], &serde_json::to_vec(&broken).unwrap());
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains(diagnostic));
    }
}

#[test]
fn duplicate_workspace_ownership_fails() {
    let mut roster: serde_json::Value = serde_json::from_slice(EXAMPLE).unwrap();
    roster["seats"][0]["role"] = serde_json::json!("captain");
    roster["seats"][0]["workspace"] = serde_json::json!("orbit");
    let result = run(&["roster", "check"], &serde_json::to_vec(&roster).unwrap());
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("more than one captain"));
}

#[test]
fn roster_versions_and_parent_errors() {
    let mut roster: serde_json::Value = serde_json::from_slice(EXAMPLE).unwrap();
    assert!(run(&["roster", "check"], EXAMPLE).status.success());
    roster["version"] = 2.into();
    roster["seats"][1]["role"] = "advisor".into();
    roster["seats"][1]["reports_to"] = "chief".into();
    let encode = |roster: &serde_json::Value| serde_json::to_vec(roster).unwrap();
    assert!(run(&["roster", "check"], &encode(&roster)).status.success());
    roster["seats"][1]["reports_to"] = "missing".into();
    let result = run(&["roster", "check"], &encode(&roster));
    assert!(String::from_utf8_lossy(&result.stderr).contains("unknown_parent"));
    roster["seats"][1]["reports_to"] = "chief".into();
    roster["seats"][0]["reports_to"] = roster["seats"][1]["name"].clone();
    let result = run(&["roster", "check"], &encode(&roster));
    assert!(String::from_utf8_lossy(&result.stderr).contains("roster_cycle"));
}

#[test]
fn roster_apply_replaces_without_changing_joined_seats() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room");
    let room_arg = room.to_str().unwrap();
    in_room(
        &root,
        root.path(),
        &["mail", "join", "chief", "--room", room_arg],
    );
    let apply = |input: &[u8], json: bool| {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(["roster", "apply", "--room", room_arg]);
        if json {
            command.arg("--json");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    };
    let refused = apply(EXAMPLE, false);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("roster_version_required"));
    let mut roster: serde_json::Value = serde_json::from_slice(EXAMPLE).unwrap();
    roster["version"] = 2.into();
    roster["seats"][1]["reports_to"] = "chief".into();
    let result = apply(&serde_json::to_vec(&roster).unwrap(), true);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()["seats"],
        4
    );
    {
        let store = formation_store::Store::open(&room).unwrap();
        let seats = store.read().unwrap().roster().seats().unwrap();
        let aide = seats
            .iter()
            .find(|seat| seat.name == roster["seats"][1]["name"])
            .unwrap();
        assert_eq!(aide.reports_to.as_deref(), Some("chief"));
    }
    roster["seats"] = serde_json::json!([{
        "name": "new", "role": "advisor", "host": "headless", "workspace": "orbit"
    }]);
    roster["routes"] = serde_json::json!([]);
    let result = apply(&serde_json::to_vec(&roster).unwrap(), false);
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("1 seats"));
    let store = formation_store::Store::open(&room).unwrap();
    let snapshot = store.read().unwrap();
    let seats = snapshot.roster().seats().unwrap();
    assert_eq!(seats.len(), 1);
    assert_eq!(
        (
            &*seats[0].name,
            &*seats[0].role,
            seats[0].workspace.as_deref()
        ),
        ("new", "advisor", Some("orbit"))
    );
    assert!(snapshot.seats().contains("chief").unwrap());
}

#[test]
fn roster_accepts_antigravity_host_and_rejects_unknown_host() {
    let roster = serde_json::json!({
        "version": 2,
        "seats": [
            {"name": "chief", "role": "chief", "host": "claude-desktop"},
            {"name": "captain", "role": "captain", "host": "codex-desktop", "workspace": "app"},
            {"name": "sentry", "role": "sentry", "host": "headless", "reports_to": "chief"},
            {"name": "antigravity", "role": "worker", "host": "antigravity", "reports_to": "chief"}
        ],
        "routes": []
    });
    let bytes = serde_json::to_vec(&roster).unwrap();
    assert!(formation_store::decode(&bytes).is_ok());

    let checked = run(&["roster", "check", "--json"], &bytes);
    assert!(checked.status.success(), "{:?}", checked.stderr);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&checked.stdout).unwrap()["seats"],
        4
    );

    let mut version_one = roster.clone();
    version_one["version"] = 1.into();
    for seat in version_one["seats"].as_array_mut().unwrap() {
        seat.as_object_mut().unwrap().remove("reports_to");
    }
    let version_one = run(
        &["roster", "check", "--json"],
        &serde_json::to_vec(&version_one).unwrap(),
    );
    assert!(version_one.status.success(), "{:?}", version_one.stderr);

    let root = TempRoot::new("FORMATION").unwrap();
    let room_path = root.path().join("room");
    let room = room_path.to_str().unwrap();
    in_room(
        &root,
        &root.home(),
        &["mail", "join", "chief", "--room", room],
    );
    let mut apply = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["roster", "apply", "--room", room, "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    apply.stdin.take().unwrap().write_all(&bytes).unwrap();
    let applied = apply.wait_with_output().unwrap();
    assert!(applied.status.success(), "{:?}", applied.stderr);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&applied.stdout).unwrap()["seats"],
        4
    );

    let mut unknown = roster;
    unknown["seats"][3]["host"] = "unknown-host".into();
    let unknown_bytes = serde_json::to_vec(&unknown).unwrap();
    assert!(formation_store::decode(&unknown_bytes).is_err());
    assert!(!run(&["roster", "check"], &unknown_bytes).status.success());

    let mut apply_unknown = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["roster", "apply", "--room", room])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    apply_unknown
        .stdin
        .take()
        .unwrap()
        .write_all(&unknown_bytes)
        .unwrap();
    let rejected = apply_unknown.wait_with_output().unwrap();
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("invalid_roster"));
}

#[test]
fn roster_check_creates_no_room() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("missing-room");
    let mut child = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .env("FORMATION_ROOM", &room)
        .args(["roster", "check"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(EXAMPLE).unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    assert!(!room.exists());
}

#[test]
fn grant_list_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap().to_owned();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["0-chief", "orbit-capt", "site-capt"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", &room]);
    }
    let roster = serde_json::json!({
        "version": 2,
        "seats": [
            {
                "name": "0-chief",
                "role": "chief",
                "host": "claude-desktop"
            },
            {
                "name": "orbit-capt",
                "role": "captain",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-chief"
            },
            {
                "name": "site-capt",
                "role": "captain",
                "workspace": "site",
                "host": "codex-desktop",
                "reports_to": "0-chief"
            }
        ],
        "routes": []
    });
    let mut apply = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["roster", "apply", "--room", &room])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    apply
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&roster).unwrap())
        .unwrap();
    assert!(apply.wait_with_output().unwrap().status.success());

    in_room(
        &root,
        &cwd,
        &[
            "grant",
            "add",
            "--room",
            &room,
            "--as",
            "0-chief",
            "--to",
            "chief",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--limit",
            "reversible workspace settings",
            "--for",
            "day",
            "--source",
            "advisor chat 12:00",
        ],
    );
    in_room(
        &root,
        &cwd,
        &[
            "grant",
            "withhold",
            "--room",
            &room,
            "--as",
            "0-chief",
            "--to",
            "captain",
            "--class",
            "land",
            "--workspace",
            "site",
            "--for",
            "day",
            "--source",
            "advisor chat 12:30",
        ],
    );

    let house = serde_json::json!({
        "version": 1,
        "grants": [{
            "effect": "grant",
            "to": "captain",
            "class": "operator",
            "workspace": "site",
            "limit": "answering a tracker decision that a later change can undo",
            "source": "house grants file"
        }]
    });
    let mut load = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["grant", "load", "--room", &room, "--as", "0-chief"])
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    load.stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&house).unwrap())
        .unwrap();
    let loaded = load.wait_with_output().unwrap();
    assert!(loaded.status.success());
    goldens
        .check(
            "output/grant-load.json",
            &String::from_utf8(loaded.stdout).unwrap(),
        )
        .unwrap();

    #[cfg(unix)]
    for columns in [120, 200] {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .current_dir(&cwd)
            .args(["grant", "list", "--room", &room])
            .env("NO_COLOR", "1")
            .env_remove("COLUMNS");
        let output = support::on_terminal_sized(command, columns);
        assert!(output.status.success(), "{}", output.stderr);
        assert_table_width(&output.stdout, columns as usize, 4);
        assert!(output.stdout.contains("self-entered"));
        if columns == 120 {
            assert!(output.stdout.contains('…'));
        }
    }
    goldens
        .check(
            "output/grant-list-room.txt",
            &in_room(&root, &cwd, &["grant", "list", "--room", &room]),
        )
        .unwrap();
    goldens
        .check(
            "output/grant-list-room.json",
            &redact_timestamps(&in_room(
                &root,
                &cwd,
                &["grant", "list", "--room", &room, "--json"],
            )),
        )
        .unwrap();
    goldens
        .check(
            "output/grant-list-seat.txt",
            &in_room(
                &root,
                &cwd,
                &["grant", "list", "--room", &room, "--seat", "site-capt"],
            ),
        )
        .unwrap();
    goldens
        .check(
            "output/grant-list-seat.json",
            &in_room(
                &root,
                &cwd,
                &[
                    "grant",
                    "list",
                    "--room",
                    &room,
                    "--seat",
                    "site-capt",
                    "--json",
                ],
            ),
        )
        .unwrap();
}

#[test]
fn request_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("trial");
    let room = room.to_str().unwrap();
    for seat in ["chief", "app-captain"] {
        let out = run(&["mail", "join", seat, "--room", room], b"");
        assert!(out.status.success(), "{out:?}");
    }
    let roster = br#"{"version":2,"routes":[],"seats":[
        {"name":"chief","role":"chief","host":"headless"},
        {"name":"app-captain","role":"captain","host":"headless",
         "workspace":"app","reports_to":"chief"}
    ]}"#;
    let out = run(&["roster", "apply", "--room", room], roster);
    assert!(out.status.success(), "{out:?}");
    let out = run(
        &[
            "request",
            "open",
            "--room",
            room,
            "--as",
            "app-captain",
            "--json",
            "--class",
            "land",
            "--record",
            "reviewed-change",
            "--ask",
            "Land the reviewed change?",
            "--option",
            "a: Land",
            "--option",
            "b: Wait",
            "--recommend",
            "a",
            "--settle",
            "a",
        ],
        b"",
    );
    assert!(out.status.success(), "{out:?}");
    let opened: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let id = opened["id"].as_str().unwrap();
    let normalize = |out: Output| {
        assert!(out.status.success(), "{out:?}");
        redact_timestamps(std::str::from_utf8(&out.stdout).unwrap()).replace(id, "<request>")
    };
    goldens
        .check("output/request-show.json", &normalize(out))
        .unwrap();
    #[cfg(unix)]
    {
        for columns in [80, 120, 200] {
            let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
            command
                .args(["request", "list", "--room", room])
                .env("NO_COLOR", "1")
                .env_remove("COLUMNS");
            let output = support::on_terminal_sized(command, columns);
            assert!(output.status.success(), "{}", output.stderr);
            assert_eq!(output.stdout.lines().count(), 2);
            let row = output.stdout.lines().nth(1).unwrap();
            for fixed in [
                id,
                "settled",
                "land",
                "a: Land | b: Wait",
                "app-captain",
                "catalog",
            ] {
                assert!(row.contains(fixed), "{row}");
            }
            if columns == 200 {
                assert_table_width(&output.stdout, 200, 2);
            } else {
                assert!(row.contains('…'), "{row}");
            }
        }
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .args(["request", "list", "--room", room])
            .env("NO_COLOR", "1");
        let output = support::on_terminal_sized(command, 120);
        assert!(output.status.success(), "{}", output.stderr);
        goldens
            .check(
                "output/request-list.txt",
                &output.stdout.replace(id, "<request>"),
            )
            .unwrap();
    }
    let shown = run(&["request", "show", id, "--room", room], b"");
    goldens
        .check(
            "output/request-show.txt",
            &redact_short_times(&normalize(shown)),
        )
        .unwrap();
}

#[test]
fn roster_show_compares_planned_and_joined_without_touching_presence() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let room = "show-room";
    let session = [("CLAUDE_CODE_SESSION_ID", "show-session")];
    let joined = in_room_env(
        &root,
        &cwd,
        &session,
        &["mail", "join", "chief", "--room", room],
    );
    assert!(joined.status.success());
    in_room(&root, &cwd, &["mail", "join", "extra", "--room", room]);
    let no_roster = in_room(&root, &cwd, &["roster", "show", room, "--json"]);
    assert!(no_roster.contains("\"roster_applied\":false"));
    let roster = br#"{"version":2,"routes":[],"seats":[
        {"name":"chief","role":"chief","host":"headless",
         "model":"opus","effort":"high","record":"record-id"},
        {"name":"worker","role":"worker","host":"headless","reports_to":"chief"}]}"#;
    let mut child = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["roster", "apply", "--room", room])
        .env("CLAUDE_CODE_SESSION_ID", "show-session")
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(roster).unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    let room_path = root.home().join(".formation/rooms").join(room);
    let store = formation_store::Store::open(&room_path).unwrap();
    in_room(
        &root,
        &cwd,
        &[
            "watch", "add", "check", "--room", room, "--as", "chief", "--", "true",
        ],
    );
    in_room(
        &root,
        &cwd,
        &[
            "request",
            "open",
            "--room",
            room,
            "--as",
            "chief",
            "--json",
            "--class",
            "land",
            "--record",
            "change",
            "--ask",
            "Land?",
            "--option",
            "a: Yes",
            "--option",
            "b: No",
            "--recommend",
            "a",
        ],
    );

    in_room(
        &root,
        &cwd,
        &[
            "mail", "send", "extra", "--room", room, "--as", "chief", "--id", "one", "--body",
            "hello",
        ],
    );
    let who: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["mail", "who", "--room", room, "--as", "chief", "--json"],
    ))
    .unwrap();
    #[cfg(unix)]
    {
        let terminal_json = |args: &[&str]| {
            let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
            command.args(args).current_dir(&cwd);
            let output = support::on_terminal(command);
            assert!(output.status.success(), "{}", output.stderr);
            serde_json::from_str::<serde_json::Value>(&output.stdout).unwrap()
        };
        let status = terminal_json(&["status", "--room", room, "--json"]);
        let log = terminal_json(&["mail", "log", "--room", room, "--json"]);
        let requests = terminal_json(&["request", "list", "--room", room, "--json"]);
        let watches: serde_json::Value = serde_json::from_str(&in_room(
            &root,
            &cwd,
            &["watch", "list", "--room", room, "--as", "chief", "--json"],
        ))
        .unwrap();
        assert_eq!(
            status["requests"]["admiral"],
            requests.as_array().unwrap().len()
        );
        assert_eq!(
            status["watches_on"],
            watches["watches"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|watch| watch["state"] == "on")
                .count()
        );
        assert_eq!(status["reader"]["active"], watches["reader"]["active"]);
        assert_eq!(status["recent"], log["messages"]);
        assert_eq!(status["roster"]["seats"].as_array().unwrap().len(), 2);
        assert_eq!(status["roster"]["not_on_roster"][0]["name"], "extra");
        assert!(status["roster"]["seats"][1]["live"].is_null());
    }
    let before = store.read().unwrap().seats().mailboxes().unwrap();
    let shown = in_room_env(&root, &cwd, &session, &["roster", "show", "--json"]);
    assert!(
        shown.status.success(),
        "{}",
        String::from_utf8_lossy(&shown.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(value["applied_by"], "chief");
    assert_eq!(value["seats"][0]["model"], "opus");
    assert!(value["seats"][1]["live"].is_null());
    assert_eq!(value["not_on_roster"][0]["name"], "extra");
    // The admiral's seat heads `mail who` and is the tree's root, never "not on the roster".
    assert_eq!(who["seats"][0]["name"], "admiral");
    assert_eq!(value["not_on_roster"].as_array().unwrap().len(), 1);
    assert_eq!(value["seats"][0]["live"], who["seats"][1]);
    assert_eq!(value["not_on_roster"][0], who["seats"][2]);
    let after = store.read().unwrap().seats().mailboxes().unwrap();
    assert_eq!(
        before.iter().map(|seat| seat.seen).collect::<Vec<_>>(),
        after.iter().map(|seat| seat.seen).collect::<Vec<_>>()
    );
    let human = in_room(&root, &cwd, &["roster", "show", room]);
    goldens
        .check(
            "output/roster-show.txt",
            &redact_short_times(&redact_timestamps(&human)),
        )
        .unwrap();
    goldens
        .check(
            "output/roster-show.json",
            &redact_timestamps(std::str::from_utf8(&shown.stdout).unwrap()),
        )
        .unwrap();
    let missing = run(&["roster", "show"], b"");
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("room_required"));
}

#[test]
fn roster_close_and_list_preserve_the_first_close_and_mail() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = &root.home();
    let rooms = cwd.join(".formation/rooms");
    let session = [("CLAUDE_CODE_SESSION_ID", "chief-session")];
    let joined = in_room_env(
        &root,
        cwd,
        &session,
        &["mail", "join", "chief", "--room", "earlier"],
    );
    assert!(joined.status.success(), "{joined:?}");
    in_room(&root, cwd, &["mail", "join", "solo", "--room", "later"]);
    let no_roster = in_room(&root, cwd, &["roster", "show", "later"]);
    let lines: Vec<_> = no_roster.lines().collect();
    assert_eq!(lines.len(), 3, "{no_roster}");
    assert_eq!(
        lines[1].split_whitespace().collect::<Vec<_>>(),
        ["SEAT", "PRESENCE", "UNREAD"]
    );
    assert!(lines[2].starts_with("solo"), "{no_roster}");
    let applied = apply_roster(&root, "earlier");
    assert!(applied.status.success(), "{applied:?}");
    let store = formation_store::Store::open(&rooms.join("earlier")).unwrap();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    store
        .write(|tx| {
            tx.roster().stamp(now - 600, Some("chief"))?;
            tx.seats().touch("chief", now)?;
            Ok(())
        })
        .unwrap();

    let close = in_room_env(&root, cwd, &session, &["roster", "close"]);
    assert!(close.status.success(), "{close:?}");
    let close_text = String::from_utf8(close.stdout).unwrap();
    goldens
        .check("output/roster-close.txt", &redact_timestamps(&close_text))
        .unwrap();
    let after_close = room_files(&rooms.join("earlier"));
    let repeat = in_room(&root, cwd, &["roster", "close", "--room", "earlier"]);
    assert_eq!(repeat, close_text);
    assert_eq!(after_close, room_files(&rooms.join("earlier")));
    let close_json = in_room(
        &root,
        cwd,
        &["roster", "close", "--room", "earlier", "--json"],
    );
    goldens
        .check("output/roster-close.json", &redact_timestamps(&close_json))
        .unwrap();
    let closed: serde_json::Value = serde_json::from_str(&close_json).unwrap();
    assert_eq!(closed["closed_by"], "chief");

    let show = in_room(&root, cwd, &["roster", "show", "earlier"]);
    goldens
        .check(
            "output/roster-show-closed.txt",
            &redact_short_times(&redact_timestamps(&show)),
        )
        .unwrap();
    let show = in_room(&root, cwd, &["roster", "show", "earlier", "--json"]);
    let show: serde_json::Value = serde_json::from_str(&show).unwrap();
    assert_eq!(show["status"], "closed");
    assert_eq!(show["closed_at"], closed["closed_at"]);
    let chief = show["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "chief")
        .unwrap();
    assert_eq!(chief["live"]["held"], false);
    assert!(chief["live"]["seen"].is_string());

    let refused = apply_roster(&root, "earlier");
    assert!(!refused.status.success());
    let error: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "room_closed");
    in_room(&root, cwd, &["mail", "join", "late", "--room", "earlier"]);
    in_room(
        &root,
        cwd,
        &[
            "mail",
            "send",
            "late",
            "--room",
            "earlier",
            "--as",
            "chief",
            "--id",
            "one",
            "--body",
            "mail after close",
        ],
    );
    let inbox = in_room(
        &root,
        cwd,
        &["mail", "inbox", "--room", "earlier", "--as", "late"],
    );
    assert!(inbox.contains("mail after close"));
    let latest = now + 60;
    store.write(|tx| tx.seats().touch("late", latest)).unwrap();

    #[cfg(unix)]
    for columns in [120, 200] {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .current_dir(cwd)
            .args(["roster", "list"])
            .env("NO_COLOR", "1")
            .env_remove("COLUMNS");
        let output = support::on_terminal_sized(command, columns);
        assert!(output.status.success(), "{}", output.stderr);
        assert_table_width(&output.stdout, columns as usize, 3);
    }
    let before = room_files(&cwd.join(".formation"));
    let list = in_room(&root, cwd, &["roster", "list"]);
    goldens
        .check(
            "output/roster-list.txt",
            &redact_short_times(&redact_timestamps(&list)),
        )
        .unwrap();
    let list = in_room(&root, cwd, &["roster", "list", "--json"]);
    goldens
        .check("output/roster-list.json", &redact_timestamps(&list))
        .unwrap();
    let list: Vec<serde_json::Value> = serde_json::from_str(&list).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["room"], "later");
    assert_eq!(list[1]["room"], "earlier");
    assert_eq!(list[1]["closed_at"], closed["closed_at"]);
    assert_eq!(list[1]["closed_by"], "chief");
    assert_eq!(
        list[0]["seats"],
        serde_json::json!({"held":0,"planned":null,"joined":1})
    );
    assert_eq!(
        list[1]["seats"],
        serde_json::json!({"held":1,"planned":2,"joined":2})
    );
    assert_eq!(
        list[1]["last_seen"],
        formation_store::contract::rfc3339(latest).unwrap(),
    );
    for (index, status) in ["active", "closed"].into_iter().enumerate() {
        let filtered = in_room(
            &root,
            cwd,
            &["roster", "list", "--status", status, "--json"],
        );
        let filtered: Vec<serde_json::Value> = serde_json::from_str(&filtered).unwrap();
        assert_eq!(filtered, list[index..=index]);
    }
    assert_eq!(before, room_files(&cwd.join(".formation")));
}

#[test]
fn roster_list_leaves_empty_and_unreadable_rooms_alone() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = &root.home();
    let home = cwd.join(".formation");
    let empty = in_room_env(&root, cwd, &[], &["roster", "list", "--json"]);
    assert!(empty.status.success(), "{empty:?}");
    assert_eq!(empty.stdout, b"[]\n");
    assert!(!home.exists());
    let external = cwd.join("outside");
    let external = external.to_str().unwrap();
    let session = [("CLAUDE_CODE_SESSION_ID", "external-session")];
    let joined = in_room_env(
        &root,
        cwd,
        &session,
        &["mail", "join", "chief", "--room", external],
    );
    assert!(joined.status.success(), "{joined:?}");
    let closed = in_room_env(
        &root,
        cwd,
        &session,
        &["roster", "close", "--room", external],
    );
    assert!(closed.status.success(), "{closed:?}");
    let shown = in_room(&root, cwd, &["roster", "show", external]);
    assert!(shown.contains("closed"));
    let shown = in_room(&root, cwd, &["roster", "show", external, "--json"]);
    let shown: serde_json::Value = serde_json::from_str(&shown).unwrap();
    assert!(!shown["roster_applied"].as_bool().unwrap());
    in_room(&root, cwd, &["mail", "join", "chief", "--room", "healthy"]);
    let unjoined = in_room_env(&root, cwd, &[], &["roster", "close", "--room", "healthy"]);
    assert!(!unjoined.status.success(), "{unjoined:?}");
    assert!(String::from_utf8_lossy(&unjoined.stderr).contains("seat_required"));
    in_room(
        &root,
        cwd,
        &["mail", "join", "chief", "--room", "missing-wal"],
    );
    std::fs::remove_file(home.join("rooms/missing-wal/inbox.sqlite3-wal")).unwrap();
    let broken = home.join("rooms/broken");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&broken)
        .unwrap();
    let db = broken.join("inbox.sqlite3");
    std::fs::write(&db, b"not a room database").unwrap();
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();

    let before = room_files(&home);
    let output = in_room_env(&root, cwd, &[], &["roster", "list", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let list: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["room"], "healthy");
    assert_eq!(list[0]["status"], "active");
    let diagnostics = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<_> = diagnostics.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("room broken:"));
    assert!(lines[1].contains("room missing-wal:"));
    assert_eq!(before, room_files(&home));
}

fn apply_roster(root: &TempRoot, room: &str) -> Output {
    let mut child = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["roster", "apply", "--room", room])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            br#"{"version":2,"routes":[],"seats":[
        {"name":"chief","role":"chief","host":"headless"},
        {"name":"captain","role":"captain","host":"headless","workspace":"app"}]}"#,
        )
        .unwrap();
    child.wait_with_output().unwrap()
}

fn room_files(root: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            files.extend(room_files(&entry.path()));
        } else {
            files.insert(entry.path(), std::fs::read(entry.path()).unwrap());
        }
    }
    files
}

#[cfg(unix)]
#[test]
fn mail_log_and_show_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["alpha", "beta", "gamma"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", room]);
    }
    for (sender, recipient, id, body, reply) in [
        ("alpha", "beta", "one", "first\nsecond", &[][..]),
        ("beta", "gamma", "two", "other", &["--re", "1"][..]),
    ] {
        let mut args = vec![
            "mail", "send", recipient, "--as", sender, "--room", room, "--id", id, "--body", body,
        ];
        args.extend_from_slice(reply);
        in_room(&root, &cwd, &args);
    }
    for (name, args, env) in [
        (
            "output/mail-log.txt",
            vec!["mail", "log", "--as", "admiral", "--room", room],
            &HUMAN[..],
        ),
        (
            "output/mail-log.json",
            vec!["mail", "log", "--as", "admiral", "--room", room, "--json"],
            &[][..],
        ),
        (
            "output/mail-log-threads.txt",
            vec![
                "mail",
                "log",
                "--as",
                "admiral",
                "--room",
                room,
                "--threads",
            ],
            &HUMAN[..],
        ),
        (
            "output/mail-log-threads.json",
            vec![
                "mail",
                "log",
                "--as",
                "admiral",
                "--room",
                room,
                "--threads",
                "--json",
            ],
            &[][..],
        ),
        (
            "output/mail-show.txt",
            vec!["mail", "show", "1", "--as", "beta", "--room", room],
            &HUMAN[..],
        ),
        (
            "output/mail-show.json",
            vec![
                "mail", "show", "2", "--as", "beta", "--room", room, "--json",
            ],
            &[][..],
        ),
    ] {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.current_dir(&cwd).args(&args);
        for (key, value) in env {
            cmd.env(key, value);
        }
        let output = support::on_terminal(cmd);
        assert!(output.status.success(), "{:?}", output.stderr);
        goldens
            .check(
                name,
                &redact_short_times(&redact_timestamps(&output.stdout)),
            )
            .unwrap();
    }
    // A thread row leads with its first envelope's receipt, which `mail show` takes.
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd).args([
        "mail",
        "log",
        "--as",
        "admiral",
        "--room",
        room,
        "--threads",
    ]);
    let threads = support::on_terminal(cmd).stdout;
    let receipt = threads
        .lines()
        .nth(1)
        .and_then(|row| row.split_whitespace().next())
        .unwrap()
        .to_owned();
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd).args([
        "mail", "show", &receipt, "--as", "admiral", "--room", room, "--json",
    ]);
    let shown = support::on_terminal(cmd);
    assert!(shown.status.success(), "{}", shown.stderr);
    let shown: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
    assert_eq!(shown["message"]["receipt"].to_string(), receipt);
    let read = |seat: &str, extra: &[&str]| {
        let mut args = vec!["mail", "log", "--as", seat, "--room", room, "--json"];
        args.extend_from_slice(extra);
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.current_dir(&cwd).args(&args);
        let result = support::on_terminal(cmd);
        assert!(result.status.success(), "{:?}", result.stderr);
        serde_json::from_str::<serde_json::Value>(&result.stdout).unwrap()
    };
    let store = formation_store::Store::open(root.path()).unwrap();
    let before_presence = store.read().unwrap().seats().presence().unwrap();
    let before_messages = read("admiral", &[]);

    assert_eq!(
        read("admiral", &[])["messages"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        read("alpha", &["--seat", "gamma"])["messages"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        read("admiral", &["--with", "gamma"])["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        read("admiral", &["--limit", "1"])["messages"][0]["id"],
        "two"
    );
    assert_eq!(
        read("admiral", &["--since", "2100-01-01T00:00:00Z"])["messages"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let denied = in_room_env(
        &root,
        &cwd,
        &[],
        &["mail", "show", "2", "--as", "alpha", "--room", room],
    );
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("mail_forbidden"));
    let missing = in_room_env(
        &root,
        &cwd,
        &[],
        &["mail", "show", "999", "--as", "alpha", "--room", room],
    );
    assert!(String::from_utf8_lossy(&missing.stderr).contains("unknown_receipt"));
    assert_eq!(
        before_presence,
        store.read().unwrap().seats().presence().unwrap()
    );
    assert_eq!(before_messages, read("admiral", &[]));
    store
        .write(|tx| {
            let receipt = tx
                .messages()
                .insert("beta", "gamma", "watch", "probe\nfull", 100)?;
            tx.messages().mark_watch(receipt, "probe-watch", "beta")?;
            for index in 0..50 {
                tx.messages()
                    .insert("beta", "gamma", &format!("bulk-{index}"), "bulk", 100)?;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        read("admiral", &[])["messages"].as_array().unwrap().len(),
        50
    );
    let watches = read("admiral", &["--seat", "gamma", "--limit", "100"]);
    assert!(
        watches["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["watch_name"] == "probe-watch")
    );
    let no_watch = read("admiral", &["--no-watch", "--limit", "100"]);
    assert!(
        no_watch["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|message| message["watch_name"].is_null())
    );
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd)
        .args(["mail", "log", "--room", room, "--full", "--limit", "100"]);
    // Each line of a body keeps its indent under the header line.
    assert!(
        support::on_terminal(cmd)
            .stdout
            .contains("\n  probe\n  full\n")
    );
    // A watch's mail names the watch as its sender.
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd).args([
        "mail", "log", "--room", room, "--seat", "gamma", "--limit", "100",
    ]);
    let text = support::on_terminal(cmd).stdout;
    let row = text.lines().find(|row| row.ends_with("probe")).unwrap();
    assert!(row.contains("  watch probe-watch  "), "{row:?}");
}

/// Each `HH:MM` in `text` replaced with `00:00`, which keeps a short time's width.
fn redact_short_times(text: &str) -> String {
    let bytes = text.as_bytes();
    let is_time = |at: usize| {
        bytes.get(at..at + 5).is_some_and(|window| {
            window[..2].iter().all(u8::is_ascii_digit)
                && window[2] == b':'
                && window[3..].iter().all(u8::is_ascii_digit)
        })
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(character) = text[at..].chars().next() {
        if is_time(at) {
            out.push_str("00:00");
            at += 5;
        } else {
            out.push(character);
            at += character.len_utf8();
        }
    }
    out
}

#[cfg(unix)]
#[test]
fn mail_log_rows_fit_the_width() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().to_str().unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["chief", "worker"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", room]);
    }
    let long =
        "Each envelope stays on one line, and its first line is cut at the width. ".repeat(4);
    let long = long.trim_end();
    for (sender, recipient, id, body, reply) in [
        ("chief", "worker", "long", long, &[][..]),
        (
            "worker",
            "chief",
            "answer",
            "short answer",
            &["--re", "1"][..],
        ),
    ] {
        let mut args = vec![
            "mail", "send", recipient, "--as", sender, "--room", room, "--id", id, "--body", body,
        ];
        args.extend_from_slice(reply);
        in_room(&root, &cwd, &args);
    }
    // Chief sent one envelope and received the other, and reads both through a pipe too.
    let log = ["mail", "log", "--as", "chief", "--room", room];
    let on_terminal = |columns: u16, extra: &[&str]| {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.current_dir(&cwd).args(log).args(extra);
        let output = support::on_terminal_sized(cmd, columns);
        assert!(output.status.success(), "{}", output.stderr);
        output.stdout
    };
    for columns in [120, 200] {
        for (extra, records) in [(&[][..], 2), (&["--threads"][..], 1)] {
            let text = on_terminal(columns, extra);
            let lines: Vec<_> = text.lines().collect();
            assert_eq!(lines.len(), records + 1, "{extra:?} at {columns}: {text}");
            for line in &lines {
                let width = UnicodeWidthStr::width(*line);
                assert!(width <= usize::from(columns), "{line:?} is {width} columns");
            }
            let cut = lines
                .iter()
                .find(|row| row.contains("Each envelope"))
                .unwrap();
            assert!(
                cut.ends_with('…') && cut.matches('…').count() == 1,
                "{cut:?} is not cut by one marker"
            );
        }
        // `--full` has no table: each envelope is its header line with the body wrapped under it,
        // newest first, and every line of a body keeps its indent.
        let full = redact_short_times(&on_terminal(columns, &["--full"]));
        assert!(
            full.lines()
                .all(|line| UnicodeWidthStr::width(line) <= usize::from(columns)),
            "{full}"
        );
        assert!(!full.contains(long) && !full.contains("RECEIPT"), "{full}");
        assert!(
            full.starts_with(concat!(
                "#2  00:00  worker → chief  stored  re #1  id answer\n  short answer\n\n",
                "#1  00:00  chief → worker  stored  id long\n  Each envelope",
            )),
            "{full}"
        );
        assert!(
            full.lines()
                .skip(5)
                .filter(|line| !line.is_empty())
                .all(|line| line.starts_with("  ")),
            "{full}"
        );
    }
    goldens
        .check(
            "output/mail-log-full-terminal.txt",
            &redact_short_times(&on_terminal(80, &["--full"])),
        )
        .unwrap();
    goldens
        .check(
            "output/mail-log-width-terminal.txt",
            &redact_short_times(&on_terminal(120, &[])),
        )
        .unwrap();
    // With no width the human form cuts nothing, and the piped defaults are as before.
    for extra in [&[][..], &["--threads"][..], &["--full"][..]] {
        let mut args = log.to_vec();
        args.extend_from_slice(extra);
        let human = in_room_env(&root, &cwd, &HUMAN, &args);
        let human = String::from_utf8(human.stdout).unwrap();
        assert!(human.contains(long) && !human.contains('…'), "{human}");
    }
    let piped: serde_json::Value = serde_json::from_str(&in_room(&root, &cwd, &log)).unwrap();
    assert_eq!(piped["messages"][1]["body"], long);
    let mut args = log.to_vec();
    args.push("--threads");
    let threads = in_room(&root, &cwd, &args);
    assert!(
        threads.starts_with("RECEIPT") && threads.contains(long),
        "{threads}"
    );
}

#[test]
fn status_output_is_read_only() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let room = "status-room";
    for seat in ["chief", "worker", "other"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", room]);
    }
    for (to, id, body) in [
        ("worker", "one", "hello\nsecond line"),
        ("other", "two", "hello"),
    ] {
        in_room(
            &root,
            &cwd,
            &[
                "mail", "send", to, "--room", room, "--as", "chief", "--id", id, "--body", body,
            ],
        );
    }
    let store =
        formation_store::Store::open(&root.home().join(".formation/rooms").join(room)).unwrap();
    let before = store.read().unwrap().seats().mailboxes().unwrap();
    let args = ["status", "--room", room, "--as", "worker"];
    let text = in_room(&root, &cwd, &args);
    let json = in_room(
        &root,
        &cwd,
        &["status", "--room", room, "--as", "worker", "--json"],
    );
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["inbox"].as_array().unwrap().len(), 1);
    assert_eq!(value["recent"].as_array().unwrap().len(), 1);
    assert_eq!(value["recent"][0]["id"], "one");
    assert!(!value["roster"]["roster_applied"].as_bool().unwrap());
    let after = store.read().unwrap().seats().mailboxes().unwrap();
    assert_eq!(
        before
            .iter()
            .map(|seat| (seat.seen, seat.undelivered, seat.unacknowledged))
            .collect::<Vec<_>>(),
        after
            .iter()
            .map(|seat| (seat.seen, seat.undelivered, seat.unacknowledged))
            .collect::<Vec<_>>()
    );
    let normalize_status = |text: &str| {
        let sent = value["recent"][0]["sent"].as_str().unwrap();
        text.replace(&sent[11..16], "<time>")
    };
    let full = in_room(
        &root,
        &cwd,
        &["status", "--room", room, "--as", "worker", "--full"],
    );
    let recent = in_room(
        &root,
        &cwd,
        &["status", "--room", room, "--as", "chief", "--recent", "1"],
    );
    let hidden = in_room(
        &root,
        &cwd,
        &["status", "--room", room, "--as", "worker", "--recent", "0"],
    );
    assert!(!hidden.contains("recent"));
    assert!(!text.contains('\x1b'));
    #[cfg(unix)]
    for no_color in [false, true] {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.current_dir(&cwd).args(args).env_remove("NO_COLOR");
        if no_color {
            command.env("NO_COLOR", "1");
        }
        let output = support::on_terminal(command);
        assert!(output.status.success(), "{}", output.stderr);
        assert_eq!(output.stdout.contains("\x1b[2m"), !no_color);
    }
    goldens
        .check("output/status-full.txt", &normalize_status(&full))
        .unwrap();
    goldens
        .check("output/status-recent.txt", &normalize_status(&recent))
        .unwrap();
    goldens
        .check("output/status.txt", &normalize_status(&text))
        .unwrap();
    goldens
        .check("output/status.json", &redact_timestamps(&json))
        .unwrap();
}

#[test]
fn status_recent_rows_fit_the_width() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let room = "width-room";
    for seat in ["chief", "worker"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--room", room]);
    }
    for (id, body) in [("short", "hello"), ("long", LONG_BODY)] {
        in_room(
            &root,
            &cwd,
            &[
                "mail", "send", "worker", "--room", room, "--as", "chief", "--id", id, "--body",
                body,
            ],
        );
    }
    let args = ["status", "--room", room, "--as", "worker"];
    let piped = in_room(&root, &cwd, &args);
    let json = in_room(
        &root,
        &cwd,
        &["status", "--room", room, "--as", "worker", "--json"],
    );
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    // Sent times differ by minute, so each one is replaced with a placeholder of the same width.
    let normalize_width = |text: &str| {
        let mut text = text.to_owned();
        for message in value["recent"].as_array().unwrap() {
            let sent = message["sent"].as_str().unwrap();
            text = text.replace(&sent[11..16], "00:00");
        }
        text
    };
    // Through a pipe no width is known, so the long row keeps its whole body.
    let long = recent_rows(&piped)[0];
    assert!(long.ends_with(&format!("{LONG_BODY}  #2")), "{long:?}");
    goldens
        .check("output/status-width-pipe.txt", &normalize_width(&piped))
        .unwrap();
    #[cfg(unix)]
    {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.current_dir(&cwd).args(args).env("NO_COLOR", "1");
        let terminal = support::on_terminal_sized(command, TERMINAL_COLUMNS);
        assert!(terminal.status.success(), "{}", terminal.stderr);
        let narrow = usize::from(TERMINAL_COLUMNS);
        assert_rows_fit(&terminal.stdout, narrow);
        goldens
            .check(
                "output/status-width-terminal.txt",
                &normalize_width(&terminal.stdout),
            )
            .unwrap();
    }
}

/// The recent-mail rows, one per message: the lines after the watches line.
fn recent_rows(text: &str) -> Vec<&str> {
    text.lines()
        .skip_while(|line| !line.starts_with("watches"))
        .skip(1)
        .collect()
}

/// Check that two recent rows, newest first, fit `limit` display columns. The long row is cut
/// with a marker and still ends with its receipt, and the short row keeps its whole body.
fn assert_rows_fit(text: &str, limit: usize) {
    let rows = recent_rows(text);
    let [long, short] = rows.as_slice() else {
        panic!("expected two recent rows: {text}");
    };
    for row in [long, short] {
        let width = UnicodeWidthStr::width(*row);
        assert!(width <= limit, "{row:?} is {width} columns, over {limit}");
    }
    assert!(
        long.ends_with("…  #2"),
        "{long:?} lacks a marker and receipt"
    );
    let long_width = UnicodeWidthStr::width(*long);
    assert!(
        long_width + 1 >= limit,
        "{long:?} is {long_width} columns, short of {limit}"
    );
    assert!(
        short.ends_with("hello  #1") && !short.contains('…'),
        "{short:?} is not a whole fitting row"
    );
}

#[cfg(unix)]
fn assert_table_width(text: &str, width: usize, lines: usize) {
    assert_eq!(text.lines().count(), lines, "{text}");
    for line in text.lines() {
        assert!(UnicodeWidthStr::width(line) <= width, "{line}");
    }
}
