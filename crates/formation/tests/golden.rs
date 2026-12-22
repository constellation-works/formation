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

#[path = "support/evidence.rs"]
mod evidence;
mod support;

use cw_testkit::{Goldens, TempRoot, redact_timestamps};
use std::io::Write;
use std::process::{Output, Stdio};
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

use support::SpawnedChild;
use support::{bare_group, staffed};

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
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.args(args);
    let input = if args.iter().any(|arg| matches!(*arg, "-h" | "--help")) {
        &[]
    } else {
        input
    };
    support::output_with_input(&mut command, root.path(), input)
}

/// Run a help-only command without a stdin payload.
///
/// Help exits without reading stdin, so the child starts with stdin closed:
/// an early exit cannot fail the collection with `BrokenPipe`. The child is
/// owned through the panic-safe [`SpawnedChild`] guard with a wall-clock
/// deadline (STD-03 §R18, §R22).
fn run_help(args: &[&str]) -> Output {
    let root = TempRoot::new("FORMATION").unwrap();
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.args(args);
    SpawnedChild::spawn(&mut cmd).wait_within(support::CHILD_DEADLINE)
}

#[test]
fn help_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let captures: Vec<(&str, String)> = [
        ("help/root.txt", vec!["--help"]),
        ("help/init.txt", vec!["init", "--help"]),
        ("help/update.txt", vec!["update", "--help"]),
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
        ("help/group.txt", vec!["group", "--help"]),
        ("help/group-add.txt", vec!["group", "add", "--help"]),
        ("help/group-list.txt", vec!["group", "list", "--help"]),
        ("help/group-show.txt", vec!["group", "show", "--help"]),
        ("help/group-update.txt", vec!["group", "update", "--help"]),
        ("help/group-check.txt", vec!["group", "check", "--help"]),
        ("help/group-apply.txt", vec!["group", "apply", "--help"]),
        ("help/group-start.txt", vec!["group", "start", "--help"]),
        ("help/group-close.txt", vec!["group", "close", "--help"]),
        ("help/group-handoff.txt", vec!["group", "handoff", "--help"]),
        ("help/roster.txt", vec!["roster", "--help"]),
        ("help/roster-add.txt", vec!["roster", "add", "--help"]),
        ("help/roster-update.txt", vec!["roster", "update", "--help"]),
        ("help/roster-retire.txt", vec!["roster", "retire", "--help"]),
        ("help/roster-show.txt", vec!["roster", "show", "--help"]),
        ("help/roster-list.txt", vec!["roster", "list", "--help"]),
        ("help/unit.txt", vec!["unit", "--help"]),
        ("help/unit-update.txt", vec!["unit", "update", "--help"]),
        ("help/unit-add.txt", vec!["unit", "add", "--help"]),
        ("help/unit-move.txt", vec!["unit", "move", "--help"]),
        ("help/unit-list.txt", vec!["unit", "list", "--help"]),
        ("help/unit-show.txt", vec!["unit", "show", "--help"]),
        ("help/unit-retire.txt", vec!["unit", "retire", "--help"]),
        ("help/rank.txt", vec!["rank", "--help"]),
        ("help/rank-list.txt", vec!["rank", "list", "--help"]),
        ("help/rank-show.txt", vec!["rank", "show", "--help"]),
        ("help/duty-report.txt", vec!["duty", "report", "--help"]),
        ("help/duty-verify.txt", vec!["duty", "verify", "--help"]),
        ("help/duty-block.txt", vec!["duty", "block", "--help"]),
        ("help/duty-waive.txt", vec!["duty", "waive", "--help"]),
        ("help/duty-handoff.txt", vec!["duty", "handoff", "--help"]),
        ("help/duty.txt", vec!["duty", "--help"]),
        ("help/duty-check.txt", vec!["duty", "check", "--help"]),
        ("help/duty-list.txt", vec!["duty", "list", "--help"]),
        ("help/duty-show.txt", vec!["duty", "show", "--help"]),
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
        ("help/grant-list.txt", vec!["grant", "list", "--help"]),
        ("help/grant-check.txt", vec!["grant", "check", "--help"]),
        ("help/house.txt", vec!["house", "--help"]),
        ("help/house-load.txt", vec!["house", "load", "--help"]),
        ("help/house-check.txt", vec!["house", "check", "--help"]),
        ("help/rule.txt", vec!["rule", "--help"]),
        ("help/rule-list.txt", vec!["rule", "list", "--help"]),
        ("help/rule-show.txt", vec!["rule", "show", "--help"]),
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
        ("help/completions.txt", vec!["completions", "--help"]),
        (
            "output/rank-show.json",
            vec!["rank", "show", "sergeant", "--json"],
        ),
        (
            "output/unit-show.json",
            vec!["unit", "show", "platoon", "--json"],
        ),
    ]
    .into_iter()
    .map(|(name, args)| {
        let result = run(&args, b"");
        assert!(result.status.success(), "{:?}", result.stderr);
        assert!(result.stderr.is_empty());
        (name, String::from_utf8(result.stdout).unwrap())
    })
    .collect();
    // Checked on these live captures, never on the stored help files: a regeneration run
    // rewrites those one at a time, so a read here could pair a new root with an old command.
    root_help_matches_subcommands(&captures);
    options_stay_on_one_line(&captures);
    for (name, text) in &captures {
        goldens.check(name, text).unwrap();
    }
}

/// `duty show` over the shipped example `duty.toml`: global text, then the colonel's addition,
/// by phase, with the pinning digest of the exact example bytes.
#[test]
fn duty_show_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        home.join("duty.toml"),
        include_bytes!("../../../examples/duty.toml"),
    )
    .unwrap();
    for (path, mode) in [(home.clone(), 0o700), (home.join("duty.toml"), 0o600)] {
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    }
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.args(["duty", "show", "colonel", "--json"]);
    let result = support::output_with_input(&mut command, root.path(), b"");
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(result.stderr.is_empty());
    let text = String::from_utf8(result.stdout)
        .unwrap()
        .replace(root.home().to_str().unwrap(), "<home>");
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/duty-show.json", &text)
        .unwrap();
}

/// `mail join` returns group and seat IDs with occupant generation and no `seat_dir`,
/// creating only `formation.sqlite3` with no per-seat directory or session pointer files.
#[test]
fn group_join_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    bare_group::open(&home, "g-23");
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command
        .env("CODEX_THREAD_ID", "golden-group-join-sess")
        .args(["mail", "join", "chief", "--group", "g-23", "--json"]);
    let result = support::output_with_input(&mut command, root.path(), b"");
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(result.stderr.is_empty(), "{:?}", result.stderr);
    let text = String::from_utf8(result.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(parsed.get("seat_dir").is_none(), "{parsed}");
    assert!(home.join("formation.sqlite3").is_file());
    assert!(!home.join("rooms").exists());
    assert!(!home.join("sessions").exists());
    assert!(!home.join("groups").exists());
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/group-join.json", &text)
        .unwrap();
}

/// `group apply --confirm` reinforcing the example opening with a second orbit squad: the
/// committed seats, the pending start for the new sergeant and the duty snapshot pinned at opening.
#[test]
fn group_apply_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        home.join("duty.toml"),
        include_bytes!("../../../examples/duty.toml"),
    )
    .unwrap();
    for (path, mode) in [(home.clone(), 0o700), (home.join("duty.toml"), 0o600)] {
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    }
    let plan = include_bytes!("../../../examples/plan.json");
    let mut reinforced: serde_json::Value = serde_json::from_slice(plan).unwrap();
    let units = reinforced["units"].as_array_mut().unwrap();
    units.push(serde_json::json!({"id": "orbit-squad-1", "kind": "squad", "parent": "orbit"}));
    units.push(serde_json::json!({"id": "dashboard", "kind": "squad", "parent": "orbit"}));
    let reinforced = serde_json::to_vec(&reinforced).unwrap();
    let steps: [(&[&str], &[u8]); 2] = [
        (
            &[
                "group",
                "add",
                "--attempt",
                "opening-1",
                "--scribe-id",
                "g-23",
                "--json",
            ],
            plan,
        ),
        (
            &[
                "group",
                "apply",
                "g-23",
                "--revision",
                "1",
                "--confirm",
                "--json",
            ],
            &reinforced,
        ),
    ];
    let mut text = String::new();
    for (args, input) in steps {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        let result = support::output_with_input(&mut command, root.path(), input);
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        assert!(result.stderr.is_empty(), "{args:?}: {:?}", result.stderr);
        text = String::from_utf8(result.stdout).unwrap();
    }
    assert!(!home.join("groups").exists());
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.args([
        "duty",
        "show",
        "orbit-lt",
        "--assigned",
        "--group",
        "g-23",
        "--json",
    ]);
    let assigned = support::output_with_input(&mut command, root.path(), b"");
    assert!(assigned.status.success(), "{assigned:?}");
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check(
            "output/duty-assigned.json",
            &String::from_utf8(assigned.stdout).unwrap(),
        )
        .unwrap();
    let text = redact_timestamps(&text.replace(root.home().to_str().unwrap(), "<home>"));
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/group-apply.json", &text)
        .unwrap();
}

/// `unit add squad` reinforcing `orbit` with a disjoint feature squad and two same-family
/// private helpers (zero extra seats for privates, no group or seat directories created).
#[test]
fn unit_add_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        home.join("duty.toml"),
        include_bytes!("../../../examples/duty.toml"),
    )
    .unwrap();
    for (path, mode) in [(home.clone(), 0o700), (home.join("duty.toml"), 0o600)] {
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    }
    let plan = include_bytes!("../../../examples/plan.json");
    let steps: [(&[&str], &[u8]); 2] = [
        (
            &[
                "group",
                "add",
                "--attempt",
                "opening-unit-add",
                "--scribe-id",
                "g-23",
                "--json",
            ],
            plan,
        ),
        (
            &[
                "unit",
                "add",
                "squad",
                "dashboard",
                "--parent",
                "orbit",
                "--reason",
                "clear dashboard UI backlog",
                "--scope",
                "crates/ui",
                "--exit-condition",
                "dashboard PR merged and verified",
                "--private",
                "ui-helper-1",
                "--private",
                "ui-helper-2:codex",
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        ),
    ];
    let mut text = String::new();
    for (args, input) in steps {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        let result = support::output_with_input(&mut command, root.path(), input);
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        assert!(result.stderr.is_empty(), "{args:?}: {:?}", result.stderr);
        text = String::from_utf8(result.stdout).unwrap();
    }
    assert!(!home.join("groups").exists());
    assert!(!home.join("rooms").exists());
    assert!(!home.join("sessions").exists());
    let text = redact_timestamps(&text.replace(root.home().to_str().unwrap(), "<home>"));
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/unit-add.json", &text)
        .unwrap();
    for (seat, session) in [("0-colonel", "session-hq"), ("tools-capt", "session-tools")] {
        let result = support::output_with_input(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("CODEX_THREAD_ID", session)
                .args(["mail", "join", seat, "--group", "g-23", "--json"]),
            root.path(),
            b"",
        );
        assert!(result.status.success(), "{result:?}");
    }
    for (revision, args) in [
        ("2", vec!["add", "company", "tools", "--platoon", "canon"]),
        ("3", vec!["move", "scribe", "--parent", "tools"]),
    ] {
        let result = support::output_with_input(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("CODEX_THREAD_ID", "session-hq")
                .args(["unit"])
                .args(args)
                .args([
                    "--revision",
                    revision,
                    "--generation",
                    "1",
                    "--authorize-expansion",
                    "--reason",
                    "coordinate releases",
                    "--group",
                    "g-23",
                    "--json",
                ]),
            root.path(),
            b"",
        );
        assert!(result.status.success(), "{result:?}");
        if revision == "3" {
            Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
                .check(
                    "output/unit-move.json",
                    &String::from_utf8(result.stdout).unwrap(),
                )
                .unwrap();
        }
    }
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.args([
        "unit", "update", "orbit", "--mode", "defend", "--group", "g-23", "--json",
    ]);
    let result = support::output_with_input(&mut command, root.path(), b"");
    assert!(result.status.success(), "{result:?}");
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check(
            "output/unit-update.json",
            &String::from_utf8(result.stdout).unwrap(),
        )
        .unwrap();
}

/// `roster show` for an individual seat with a filed brief and normalized `[group]` title
/// prefix: both JSON and human outputs derive from the same live database snapshot with no group
/// or seat directories created.
#[test]
fn roster_show_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        home.join("duty.toml"),
        include_bytes!("../../../examples/duty.toml"),
    )
    .unwrap();
    for (path, mode) in [(home.clone(), 0o700), (home.join("duty.toml"), 0o600)] {
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    }
    let plan = include_bytes!("../../../examples/plan.json");
    let setup: [(&[&str], &[u8]); 2] = [
        (
            &[
                "group",
                "add",
                "--attempt",
                "opening-roster-v2",
                "--scribe-id",
                "g-23",
                "--json",
            ],
            plan,
        ),
        (
            &[
                "roster",
                "update",
                "orbit-sgt-1",
                "--model",
                "sol",
                "--effort",
                "medium",
                "--title",
                "scheduler",
                "--brief-line",
                "order: implement scheduler",
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        ),
    ];
    for (args, input) in setup {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        let result = support::output_with_input(&mut command, root.path(), input);
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        assert!(result.stderr.is_empty(), "{args:?}: {:?}", result.stderr);
    }

    let mut json_cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    json_cmd.args(["roster", "show", "orbit-sgt-1", "--group", "g-23", "--json"]);
    let json_out = support::output_with_input(&mut json_cmd, root.path(), b"");
    assert!(json_out.status.success(), "{:?}", json_out.stderr);
    assert!(json_out.stderr.is_empty(), "{:?}", json_out.stderr);

    let mut human_cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    human_cmd.env("FORMATION_FORMAT", "human").args([
        "roster",
        "show",
        "orbit-sgt-1",
        "--group",
        "g-23",
    ]);
    let human_out = support::output_with_input(&mut human_cmd, root.path(), b"");
    assert!(human_out.status.success(), "{:?}", human_out.stderr);
    assert!(human_out.stderr.is_empty(), "{:?}", human_out.stderr);

    assert!(!home.join("groups").exists());
    assert!(!home.join("rooms").exists());
    assert!(!home.join("sessions").exists());
    assert!(!home.join("seats").exists());

    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    goldens
        .check(
            "output/roster-show.json",
            &redact_timestamps(std::str::from_utf8(&json_out.stdout).unwrap()),
        )
        .unwrap();
    goldens
        .check(
            "output/roster-show.txt",
            &redact_timestamps(std::str::from_utf8(&human_out.stdout).unwrap()),
        )
        .unwrap();
}

/// Human `roster show` escapes direction marks and line separators in a filed brief line, as the
/// removed `card show` was fixed to do; JSON keeps the stored value.
#[test]
fn roster_show_escapes_direction_marks_and_separators_in_a_brief_line() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        home.join("duty.toml"),
        include_bytes!("../../../examples/duty.toml"),
    )
    .unwrap();
    for (path, mode) in [(home.clone(), 0o700), (home.join("duty.toml"), 0o600)] {
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    }
    let plan = include_bytes!("../../../examples/plan.json");
    let brief_line = "order: stand\u{202e} by\u{2028}now";
    let setup: [(&[&str], &[u8]); 2] = [
        (
            &[
                "group",
                "add",
                "--attempt",
                "opening-roster-v2",
                "--scribe-id",
                "g-23",
                "--json",
            ],
            plan,
        ),
        (
            &[
                "roster",
                "update",
                "orbit-sgt-1",
                "--model",
                "sol",
                "--effort",
                "medium",
                "--title",
                "scheduler",
                "--brief-line",
                brief_line,
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        ),
    ];
    for (args, input) in setup {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        let result = support::output_with_input(&mut command, root.path(), input);
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        assert!(result.stderr.is_empty(), "{args:?}: {:?}", result.stderr);
    }

    let mut human_cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    human_cmd.env("FORMATION_FORMAT", "human").args([
        "roster",
        "show",
        "orbit-sgt-1",
        "--group",
        "g-23",
    ]);
    let human_out = support::output_with_input(&mut human_cmd, root.path(), b"");
    assert!(human_out.status.success(), "{:?}", human_out.stderr);
    assert!(human_out.stderr.is_empty(), "{:?}", human_out.stderr);
    let shown = String::from_utf8(human_out.stdout).unwrap();
    assert!(shown.contains(r"stand\u{202e} by\u{2028}now"), "{shown}");
    assert!(!shown.contains(['\u{202e}', '\u{2028}']), "{shown}");

    let mut json_cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    json_cmd.args(["roster", "show", "orbit-sgt-1", "--group", "g-23", "--json"]);
    let json_out = support::output_with_input(&mut json_cmd, root.path(), b"");
    assert!(json_out.status.success(), "{:?}", json_out.stderr);
    assert!(json_out.stderr.is_empty(), "{:?}", json_out.stderr);
    let detail: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let order = detail["brief"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["label"] == "order")
        .unwrap_or_else(|| panic!("no order line: {detail}"));
    assert_eq!(order["text"], "stand\u{202e} by\u{2028}now");
}

#[test]
fn root_help_aliases_and_usage_errors() {
    let expected = run_help(&["--help"]);
    assert!(expected.status.success());
    assert!(expected.stderr.is_empty());
    for args in [["-h"], ["help"]] {
        let result = run_help(&args);
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        assert_eq!(result.stdout, expected.stdout, "{args:?}");
        assert_eq!(result.stderr, expected.stderr, "{args:?}");
    }

    let bare = run_help(&[]);
    assert_eq!(bare.status.code(), Some(2));
    assert!(bare.stdout.is_empty());
    assert_eq!(bare.stderr, expected.stdout);

    for command in ["not-a-command", "Shift", "artifact"] {
        let result = run_help(&[command]);
        assert_eq!(
            result.status.code(),
            Some(2),
            "{command}: {:?}",
            result.stderr
        );
        assert!(result.stdout.is_empty(), "{command}: {:?}", result.stdout);
    }
}

/// A grouped page reads the same however it is asked for, and wraps to the terminal.
#[test]
fn grouped_help_reads_the_same_in_each_form() {
    for noun in ["duty", "group", "mail", "request", "watch"] {
        let page = run_help(&[noun, "--help"]);
        assert!(page.status.success(), "{noun}: {page:?}");
        assert_eq!(run_help(&[noun, "-h"]).stdout, page.stdout, "{noun} -h");
        assert_eq!(run_help(&["help", noun]).stdout, page.stdout, "help {noun}");
        let bare = run_help(&[noun]);
        assert_eq!(bare.status.code(), Some(2), "{noun}");
        assert_eq!(bare.stderr, page.stdout, "{noun}");
    }
    let root = TempRoot::new("FORMATION").unwrap();
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.args(["request", "--help"]);
    let page = support::on_terminal_sized(cmd, 80).stdout;
    let commands = page.split("Options:").next().unwrap();
    assert!(
        commands.lines().all(|line| line.chars().count() <= 80),
        "{page}"
    );
    assert!(commands.contains("\n          "), "{page}");
}

/// Root help names each visible command and repeats that subcommand's own
/// `--help` description, so a positional mix-up or a diverged summary fails.
///
/// It reads the live captures `help_output` pins, never the stored
/// files, which a regeneration run rewrites one at a time. Only the distinct
/// `help help` invocation runs here, through the input-free bounded guard; the
/// overlapping `--help` outputs are not launched again (STD-04 §R31).
fn root_help_matches_subcommands(captures: &[(&str, String)]) {
    const COMMANDS: [&str; 17] = [
        "init",
        "update",
        "completions",
        "help",
        "group",
        "status",
        "roster",
        "unit",
        "rank",
        "duty",
        "mail",
        "watch",
        "hook",
        "grant",
        "house",
        "rule",
        "request",
    ];
    let body = capture(captures, "help/root.txt")
        .split("Options:")
        .next()
        .unwrap();
    let mut entries = Vec::new();
    for line in body.lines() {
        let Some(rest) = line.strip_prefix("  ") else {
            continue;
        };
        if rest.trim().is_empty() || rest.ends_with(':') || rest.starts_with('-') {
            continue;
        }
        let mut parts = rest.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("").to_owned();
        let about = parts.next().unwrap_or("").trim().to_owned();
        assert!(!name.is_empty() && !about.is_empty(), "{line:?}");
        entries.push((name, about));
    }
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, COMMANDS);
    for (name, about) in &entries {
        let first = if name == "help" {
            let help = run_help(&["help", "help"]);
            assert!(help.status.success(), "{name}: {:?}", help.stderr);
            assert!(help.stderr.is_empty(), "{name}: {:?}", help.stderr);
            std::str::from_utf8(&help.stdout)
                .unwrap()
                .lines()
                .next()
                .unwrap_or("")
                .to_owned()
        } else {
            capture(captures, &format!("help/{name}.txt"))
                .lines()
                .next()
                .unwrap_or("")
                .to_owned()
        };
        assert_eq!(&first, about, "{name}");
    }
}

/// Every page is captured, and each of its options is one line of at most 100 columns.
fn options_stay_on_one_line(captures: &[(&str, String)]) {
    let names: Vec<&str> = captures.iter().map(|(name, _)| *name).collect();
    let pages = captures
        .iter()
        .filter(|(name, _)| name.starts_with("help/"));
    for (page, text) in pages {
        let (before, options) = text.split_once("\nOptions:\n").unwrap();
        for line in options.split("\n\n").next().unwrap().lines() {
            assert!(line.trim_start().starts_with('-'), "{page}: {line}");
            assert!(line.chars().count() <= 100, "{page}: {line}");
        }
        if !before.lines().any(|line| line.ends_with(" <COMMAND>")) {
            continue;
        }
        let parent = page.trim_end_matches(".txt");
        for line in before.lines().filter(|line| line.starts_with("  ")) {
            let command = line.split_whitespace().next().unwrap();
            let child = match parent {
                "help/root" => format!("help/{command}.txt"),
                _ => format!("{parent}-{command}.txt"),
            };
            assert!(
                command == "help" || names.contains(&child.as_str()),
                "{child}"
            );
        }
    }
}

/// The live capture `help_output` made under `name`.
fn capture<'a>(captures: &'a [(&str, String)], name: &str) -> &'a str {
    captures
        .iter()
        .find(|(captured, _)| *captured == name)
        .map(|(_, text)| text.as_str())
        .unwrap()
}

/// Each shell's script names every top-level command, in the form that shell uses for one.
#[test]
fn completions_name_every_command_for_each_shell() {
    const COMMANDS: [&str; 15] = [
        "init", "update", "group", "status", "roster", "unit", "rank", "duty", "mail", "hook",
        "watch", "grant", "house", "rule", "request",
    ];
    for shell in ["bash", "zsh", "fish"] {
        let result = run(&["completions", shell], &[]);
        assert!(result.status.success(), "{shell}: {:?}", result.stderr);
        assert!(result.stderr.is_empty(), "{shell}: {:?}", result.stderr);
        let script = std::str::from_utf8(&result.stdout).unwrap();
        assert!(
            script.contains(if shell == "fish" {
                "-l group"
            } else {
                "--group"
            }),
            "{shell}: missing group option"
        );
        for command in COMMANDS {
            let form = match shell {
                "bash" => format!("formation,{command})"),
                "zsh" => format!("'{command}:"),
                _ => format!("-a \"{command}\""),
            };
            assert!(script.contains(&form), "{shell}: no {command}");
        }
        for removed in ["--room", "-l room", "--cli-version", "-l cli-version"] {
            assert!(!script.contains(removed), "{shell}: offers {removed}");
        }
        let zsh_roster = if shell == "zsh" {
            script
                .split("_formation__subcmd__roster_commands()")
                .nth(1)
                .and_then(|rest| rest.split("\n}").next())
                .unwrap_or("")
        } else {
            ""
        };
        for verb in ["add", "list", "show", "update", "retire"] {
            let (haystack, needle) = match shell {
                "bash" => (
                    script,
                    format!("formation__subcmd__roster__subcmd__{verb})"),
                ),
                "zsh" => (zsh_roster, format!("'{verb}:")),
                _ => (
                    script,
                    format!(
                        "__fish_formation_using_subcommand roster; and not \
                         __fish_seen_subcommand_from add list show update retire help\" -f -a \
                         \"{verb}\""
                    ),
                ),
            };
            assert!(haystack.contains(&needle), "{shell}: missing roster {verb}");
        }
    }
}

/// Open the group `trial` in the default home under `root`.
fn open_trial(root: &TempRoot) -> &'static str {
    bare_group::open(&root.home().join(".formation"), "trial");
    "trial"
}

/// A legacy room in the default home, holding `seats` and `mail` as `(from, to, id, body)`.
fn seed_legacy_room(
    root: &TempRoot,
    room: &str,
    seats: &[&str],
    mail: &[(&str, &str, &str, &str)],
) -> formation_store::Store {
    let path = root.home().join(".formation/rooms").join(room);
    let store = formation_store::Store::create(&path).unwrap();
    store
        .write(|tx| {
            for seat in seats {
                tx.seats().bind(seat, None)?;
            }
            for (from, to, id, body) in mail {
                tx.messages().insert(from, to, id, body, 1_700_000_000)?;
            }
            Ok(())
        })
        .unwrap();
    store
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
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["captain", "chief"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    in_room(
        &root,
        &cwd,
        &[
            "mail", "send", "captain", "--group", room, "--as", "chief", "--id", "who-1", "--body",
            "pending",
        ],
    );
    let who = in_room(
        &root,
        &cwd,
        &["mail", "who", "--group", room, "--as", "chief"],
    );
    goldens
        .check("output/mail-who.json", &redact_timestamps(&who))
        .unwrap();
    let human = in_room_env(
        &root,
        &cwd,
        &HUMAN,
        &["mail", "who", "--group", room, "--as", "chief"],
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
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["captain", "chief"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    for (id, body) in [("in-1", "CI finished"), ("in-2", "first line\nsecond line")] {
        in_room(
            &root,
            &cwd,
            &[
                "mail", "send", "captain", "--group", room, "--as", "chief", "--id", id, "--body",
                body,
            ],
        );
    }
    let inbox = ["mail", "inbox", "--group", room, "--as", "captain"];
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
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["captain", "chief"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    for (id, body) in [("sent-1", "CI finished"), ("sent-2", "second line")] {
        in_room(
            &root,
            &cwd,
            &[
                "mail", "send", "captain", "--group", room, "--as", "chief", "--id", id, "--body",
                body,
            ],
        );
    }
    let sent = ["mail", "sent", "--group", room, "--as", "chief"];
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
    let narrow = on_columns(&root, &cwd, 35, &sent);
    assert_eq!(left_out(&narrow.stderr), ["ID"]);
    assert_eq!(
        headers(&narrow.stdout, "RECEIPT"),
        ["RECEIPT", "TIME", "TO", "STATE"]
    );
    assert_every_column(
        &root,
        &cwd,
        &sent,
        &["RECEIPT", "TIME", "TO", "STATE", "ID"],
    );
}

#[test]
fn mail_group_required_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for (name, env, args) in [
        (
            "output/mail-group-required.json",
            &[][..],
            &["mail", "who"][..],
        ),
        (
            "output/mail-group-required.txt",
            &HUMAN[..],
            &["mail", "who"][..],
        ),
        (
            "output/mail-group-required.json",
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
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let run_in_room = |args: &[&str]| in_room(&root, &cwd, args);

    for seat in ["orbit-0-capt", "scribe-0-capt"] {
        run_in_room(&["mail", "join", seat, "--group", room]);
    }
    let watch = |seat: &str, args: &[&str]| {
        let mut full = vec!["watch", "--group", room, "--as", seat];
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
            .args(["watch", "--group", room, "--as", "scribe-0-capt", "list"]);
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
    #[cfg(unix)]
    {
        let list = ["watch", "--group", room, "--as", "scribe-0-capt", "list"];
        let every = [
            "NAME",
            "TO",
            "EVERY (s)",
            "STATE",
            "LAST READ",
            "RESULT",
            "SENT",
            "ADDED BY",
        ];
        assert_every_column(&root, &cwd, &list, &every);
        // No watch has been read, so `LAST READ` and `RESULT` are empty in every row and go
        // without a notice, and the rest fits.
        let unread = on_columns(&root, &cwd, 80, &list);
        assert_eq!(
            headers(&unread.stdout, "NAME"),
            ["NAME", "TO", "EVERY (s)", "STATE", "SENT", "ADDED BY"]
        );
        assert!(left_out(&unread.stderr).is_empty(), "{}", unread.stderr);
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        staffed::write(&root.home().join(".formation"), room, |tx| {
            for entry in tx.watch().list()? {
                tx.watch().record_read(&entry, now, "ok, 0 items")?;
            }
            Ok(())
        });
        for (columns, gone) in [
            (100, &[][..]),
            (80, &["ADDED BY"][..]),
            (70, &["SENT", "ADDED BY"][..]),
            (60, &["EVERY (s)", "SENT", "ADDED BY"][..]),
        ] {
            let output = on_columns(&root, &cwd, columns, &list);
            assert_eq!(left_out(&output.stderr), gone, "at {columns}");
            assert!(!output.stdout.contains('…'), "{}", output.stdout);
            for whole in ["attention", "scribe-0-capt", "paused", "ok, 0 items"] {
                assert!(output.stdout.contains(whole), "{}", output.stdout);
            }
        }
    }
}

#[test]
fn watch_reader_list_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["alpha", "beta"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    let watch = |args: &[&str]| {
        let mut full = vec!["watch", "--group", room, "--as", "alpha"];
        full.extend_from_slice(args);
        in_room(&root, &cwd, &full)
    };
    watch(&["add", "sample", "--", "true"]);

    let start = |seat: &str| {
        SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&cwd)
                .args(["watch", "run", "--group", room, "--as", seat]),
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
fn grant_list_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["0-colonel", "orbit-lt", "site-lt"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    let roster = serde_json::json!({
        "version": 2,
        "seats": [
            {
                "name": "0-colonel",
                "role": "colonel",
                "host": "claude-desktop"
            },
            {
                "name": "orbit-lt",
                "role": "lieutenant",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            },
            {
                "name": "site-lt",
                "role": "lieutenant",
                "workspace": "site",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            }
        ],
        "routes": []
    });
    staffed::apply(&root.home().join(".formation"), room, &roster);

    in_room(
        &root,
        &cwd,
        &[
            "grant",
            "add",
            "--group",
            room,
            "--as",
            "0-colonel",
            "--to",
            "colonel",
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
            "add",
            "--group",
            room,
            "--as",
            "0-colonel",
            "--to",
            "lieutenant",
            "--class",
            "operator",
            "--workspace",
            "site",
            "--limit",
            "answering a tracker decision that a later change can undo",
            "--for",
            "day",
            "--source",
            "advisor chat 12:30",
        ],
    );

    let house = serde_json::json!({
        "version": 1,
        "grants": [{
            "effect": "withhold",
            "to": "lieutenant",
            "class": "land",
            "workspace": "site",
            "source": "house grants file"
        }]
    });
    let mut load = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["house", "load", "--group", room, "--as", "0-colonel"])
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
            "output/house-load-v1.json",
            &String::from_utf8(loaded.stdout).unwrap(),
        )
        .unwrap();

    #[cfg(unix)]
    for columns in [120, 200] {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .current_dir(&cwd)
            .args(["grant", "list", "--group", room])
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
    #[cfg(unix)]
    {
        let list = ["grant", "list", "--group", room];
        for (columns, gone) in [
            (120, &[][..]),
            (105, &["FLAGS"][..]),
            (90, &["ENTERED BY", "FLAGS"][..]),
            (80, &["FROM", "ENTERED BY", "FLAGS"][..]),
        ] {
            let output = on_columns(&root, &cwd, columns, &list);
            assert_eq!(left_out(&output.stderr), gone, "at {columns}");
            assert_eq!(output.stdout.lines().count(), 4, "{}", output.stdout);
            for whole in [
                "withhold",
                "lieutenant",
                "direction",
                "operator",
                "standing",
            ] {
                assert!(output.stdout.contains(whole), "{}", output.stdout);
            }
        }
        assert_every_column(
            &root,
            &cwd,
            &list,
            &[
                "ID",
                "EFFECT",
                "TO",
                "CLASS",
                "WORKSPACE",
                "FOR",
                "FROM",
                "ENTERED BY",
                "FLAGS",
                "LIMIT",
            ],
        );
        // One seat's view: `FLAGS` is empty in every row, and `FROM` stays while it fits.
        let seat = ["grant", "list", "--group", room, "--seat", "site-lt"];
        let output = on_columns(&root, &cwd, 80, &seat);
        assert!(left_out(&output.stderr).is_empty(), "{}", output.stderr);
        assert_eq!(
            headers(&output.stdout, "CLASS"),
            ["CLASS", "WORKSPACE", "FROM", "LIMIT"]
        );
        let output = on_columns(&root, &cwd, 36, &seat);
        assert_eq!(left_out(&output.stderr), ["FROM"]);
        assert_eq!(
            headers(&output.stdout, "CLASS"),
            ["CLASS", "WORKSPACE", "LIMIT"]
        );
        assert_every_column(
            &root,
            &cwd,
            &seat,
            &["CLASS", "WORKSPACE", "FROM", "FLAGS", "LIMIT"],
        );
    }
    goldens
        .check(
            "output/grant-list-group.txt",
            &in_room(&root, &cwd, &["grant", "list", "--group", room]),
        )
        .unwrap();
    goldens
        .check(
            "output/grant-list-group.json",
            &redact_timestamps(&in_room(
                &root,
                &cwd,
                &["grant", "list", "--group", room, "--json"],
            )),
        )
        .unwrap();
    goldens
        .check(
            "output/grant-list-seat.txt",
            &in_room(
                &root,
                &cwd,
                &["grant", "list", "--group", room, "--seat", "site-lt"],
            ),
        )
        .unwrap();
    goldens
        .check(
            "output/grant-list-class.txt",
            &in_room(
                &root,
                &cwd,
                &["grant", "list", "--group", room, "--class", "operator"],
            ),
        )
        .unwrap();
    goldens
        .check(
            "output/grant-list-class.json",
            &in_room(
                &root,
                &cwd,
                &[
                    "grant",
                    "list",
                    "--group",
                    room,
                    "--by",
                    "workspace",
                    "--class",
                    "land",
                    "--json",
                ],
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
                    "grant", "list", "--group", room, "--seat", "site-lt", "--json",
                ],
            ),
        )
        .unwrap();
}

/// A grant limit is free text under a byte cap, so it can hold U+2028, U+2029 and U+202E.
/// Every human grant list view shows them as escapes on one row; JSON keeps the stored text.
#[test]
fn grant_list_shows_line_separators_and_bidi_marks_as_escapes() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["0-colonel", "orbit-lt"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    let roster = serde_json::json!({
        "version": 2,
        "seats": [
            {"name": "0-colonel", "role": "colonel", "host": "claude-desktop"},
            {
                "name": "orbit-lt",
                "role": "lieutenant",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            }
        ],
        "routes": []
    });
    staffed::apply(&root.home().join(".formation"), room, &roster);

    let limit = "only\u{2028}reversible\u{2029}settings\u{202e}";
    let shown = r"only\u{2028}reversible\u{2029}settings\u{202e}";
    in_room(
        &root,
        &cwd,
        &[
            "grant",
            "add",
            "--group",
            room,
            "--as",
            "0-colonel",
            "--to",
            "lieutenant",
            "--class",
            "operator",
            "--workspace",
            "orbit",
            "--limit",
            limit,
            "--for",
            "day",
            "--source",
            "advisor chat",
        ],
    );
    let raw = ['\u{2028}', '\u{2029}', '\u{202e}'];
    // The room list, one seat's effective authority, and the grouped authority view.
    for args in [
        vec!["grant", "list", "--group", room],
        vec!["grant", "list", "--group", room, "--seat", "orbit-lt"],
        vec!["grant", "list", "--group", room, "--class", "operator"],
    ] {
        let shown_text = in_room(&root, &cwd, &args);
        assert!(shown_text.contains(shown), "{args:?}: {shown_text:?}");
        assert!(!shown_text.contains(raw), "{args:?}: {shown_text:?}");
        assert_eq!(
            shown_text
                .lines()
                .filter(|line| line.contains(shown))
                .count(),
            1,
            "{args:?}: {shown_text:?}"
        );
    }
    let json: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["grant", "list", "--group", room, "--json"],
    ))
    .unwrap();
    assert_eq!(json["grants"][0]["limit"], limit);
}

#[test]
fn house_and_rule_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["0-colonel", "orbit-lt", "site-lt"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    let roster = serde_json::json!({
        "version": 2,
        "seats": [
            {"name": "0-colonel", "role": "colonel", "host": "claude-desktop"},
            {
                "name": "orbit-lt",
                "role": "lieutenant",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            },
            {
                "name": "site-lt",
                "role": "lieutenant",
                "workspace": "site",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            }
        ],
        "routes": []
    });
    staffed::apply(&root.home().join(".formation"), room, &roster);

    let catalog = serde_json::json!({
        "version": 2,
        "subjects": [
            {"name": "drain", "covers": "Starting and winding down drains"},
            {"name": "refresh", "covers": "Compacting and refreshing sessions"}
        ],
        "grants": [{
            "effect": "withhold",
            "to": "lieutenant",
            "class": "operator",
            "workspace": "site",
            "source": "house catalog"
        }],
        "rules": [
            {
                "id": "general-starts-drains",
                "to": ["lieutenant", "colonel"],
                "about": ["drain"],
                "rule": "The general starts drains; say once that one is needed.",
                "source": "colonel chat 2026-12-07"
            },
            {
                "id": "lieutenant-starts-drains",
                "to": ["lieutenant"],
                "workspace": ["site"],
                "about": ["drain"],
                "rule": "Start your site drain yourself; tell the colonel.",
                "source": "colonel chat 2026-12-07",
                "instead_of": ["general-starts-drains"]
            },
            {
                "id": "colonel-site-note",
                "to": ["colonel"],
                "workspace": ["site"],
                "about": ["refresh"],
                "rule": "Compact before site release windows.",
                "source": "colonel chat 2026-12-07"
            }
        ]
    });
    let bytes = serde_json::to_vec(&catalog).unwrap();

    let checked_txt = run(&["house", "check"], &bytes);
    assert!(checked_txt.status.success());
    goldens
        .check(
            "output/house-check.txt",
            std::str::from_utf8(&checked_txt.stdout).unwrap(),
        )
        .unwrap();
    let checked_json = run(&["house", "check", "--json"], &bytes);
    assert!(checked_json.status.success());
    goldens
        .check(
            "output/house-check.json",
            std::str::from_utf8(&checked_json.stdout).unwrap(),
        )
        .unwrap();

    let mut load_cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    load_cmd
        .args(["house", "load", "--group", room, "--as", "0-colonel"])
        .current_dir(&cwd);
    let loaded = support::output_with_input(&mut load_cmd, root.path(), &bytes);
    assert!(loaded.status.success());
    goldens
        .check(
            "output/house-load.json",
            std::str::from_utf8(&loaded.stdout).unwrap(),
        )
        .unwrap();

    goldens
        .check(
            "output/rule-list-group.txt",
            &in_room(&root, &cwd, &["rule", "list", "--group", room]),
        )
        .unwrap();
    goldens
        .check(
            "output/rule-list-group.json",
            &redact_timestamps(&in_room(
                &root,
                &cwd,
                &["rule", "list", "--group", room, "--json"],
            )),
        )
        .unwrap();
    goldens
        .check(
            "output/rule-list-seat.txt",
            &in_room(
                &root,
                &cwd,
                &["rule", "list", "--group", room, "--seat", "site-lt"],
            ),
        )
        .unwrap();
    goldens
        .check(
            "output/rule-list-seat.json",
            &redact_timestamps(&in_room(
                &root,
                &cwd,
                &[
                    "rule", "list", "--group", room, "--seat", "site-lt", "--json",
                ],
            )),
        )
        .unwrap();
    goldens
        .check(
            "output/rule-list-colonel.txt",
            &in_room(
                &root,
                &cwd,
                &["rule", "list", "--group", room, "--seat", "0-colonel"],
            ),
        )
        .unwrap();
    goldens
        .check(
            "output/rule-list-colonel.json",
            &redact_timestamps(&in_room(
                &root,
                &cwd,
                &[
                    "rule",
                    "list",
                    "--group",
                    room,
                    "--seat",
                    "0-colonel",
                    "--json",
                ],
            )),
        )
        .unwrap();
    goldens
        .check(
            "output/rule-show.txt",
            &redact_short_times(&in_room(
                &root,
                &cwd,
                &["rule", "show", "lieutenant-starts-drains", "--group", room],
            )),
        )
        .unwrap();
    goldens
        .check(
            "output/rule-show.json",
            &redact_timestamps(&in_room(
                &root,
                &cwd,
                &[
                    "rule",
                    "show",
                    "lieutenant-starts-drains",
                    "--group",
                    room,
                    "--json",
                ],
            )),
        )
        .unwrap();
}

#[test]
fn request_output() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let run = |args: &[&str], input: &[u8]| {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        support::output_with_input(&mut command, root.path(), input)
    };
    for seat in ["colonel", "app-lieutenant"] {
        in_room(
            &root,
            &root.home(),
            &["mail", "join", seat, "--group", room],
        );
    }
    let roster = serde_json::json!({"seats": [
        {"name": "colonel", "role": "colonel"},
        {"name": "app-lieutenant", "role": "lieutenant", "workspace": "app",
         "reports_to": "colonel"}
    ]});
    staffed::apply(&root.home().join(".formation"), room, &roster);
    let out = run(
        &[
            "request",
            "open",
            "--group",
            room,
            "--as",
            "app-lieutenant",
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
    // The record has a ruling now: opening it again is refused, and the refusal prints it.
    let again = run(
        &[
            "request",
            "open",
            "--group",
            room,
            "--as",
            "app-lieutenant",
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
        ],
        b"",
    );
    assert_eq!(again.status.code(), Some(1), "{again:?}");
    assert!(again.stdout.is_empty(), "{again:?}");
    let refusal = redact_timestamps(std::str::from_utf8(&again.stderr).unwrap());
    goldens
        .check(
            "output/request-open-ruling-exists.json",
            &refusal.replace(id, "<request>"),
        )
        .unwrap();
    #[cfg(unix)]
    {
        for (columns, gone) in [
            (
                80,
                &["OPTIONS", "RECOMMEND", "SETTLED BY", "CHOICE", "GRANT"][..],
            ),
            (120, &["OPTIONS", "RECOMMEND"][..]),
            (200, &[][..]),
        ] {
            let list = ["request", "list", "--group", room];
            let output = on_columns(&root, &root.home(), columns, &list);
            assert_eq!(left_out(&output.stderr), gone, "at {columns}");
            assert_eq!(output.stdout.lines().count(), 2, "{}", output.stdout);
            let row = output.stdout.lines().nth(1).unwrap();
            for whole in [id, "settled", "land"] {
                assert!(row.contains(whole), "{row}");
            }
            assert_eq!(row.contains('…'), columns == 80, "{row}");
        }
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .args(["request", "list", "--group", room])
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
    let shown = run(&["request", "show", id, "--group", room], b"");
    let shown = redact_short_times(&normalize(shown));
    assert!(
        shown.contains("settled   a, by app-lieutenant at 00:00 (grant catalog)"),
        "{shown}"
    );
    goldens.check("output/request-show.txt", &shown).unwrap();
    // With no width the list is its tab-separated rows, every field of them.
    let piped = run(&["request", "list", "--group", room], b"");
    let piped = String::from_utf8(piped.stdout).unwrap();
    assert_eq!(piped.lines().next().unwrap().split('\t').count(), 11);
    #[cfg(unix)]
    request_list_drops_optional_columns_in_order(&root, room);
    // The settled request supplies the reopen check: the reopen runs at the end of
    // this fixture, so the overturned text and JSON coverage needs no duplicate
    // joins, roster apply or self-settlement (STD-04 §R31).
    let reopened = run(
        &[
            "request",
            "reopen",
            id,
            "--group",
            room,
            "--as",
            "colonel",
            "--general",
            "--json",
        ],
        b"",
    );
    assert!(reopened.status.success(), "{reopened:?}");
    let shown = run(&["request", "show", id, "--group", room], b"");
    let shown = redact_short_times(&normalize(shown));
    assert!(
        shown.contains("overturned a, by app-lieutenant at 00:00 (grant catalog)"),
        "{shown}"
    );
    goldens
        .check("output/request-show-overturned.txt", &shown)
        .unwrap();
    let shown_json = run(&["request", "show", id, "--group", room, "--json"], b"");
    let shown_json_redacted = normalize(shown_json);
    goldens
        .check("output/request-show-overturned.json", &shown_json_redacted)
        .unwrap();
    let shown_json: serde_json::Value = serde_json::from_str(&shown_json_redacted).unwrap();
    assert_eq!(shown_json["state"], "open");
    assert_eq!(shown_json["overturned"].as_array().unwrap().len(), 1);
    assert_eq!(shown_json["overturned"][0]["option"], "a");
    assert_eq!(shown_json["overturned"][0]["seat"], "app-lieutenant");
}

/// A second request, settled under a grant with a limit, gives every optional column a value. They
/// go in order as the terminal narrows, and `request show` prints each of them.
#[cfg(unix)]
fn request_list_drops_optional_columns_in_order(root: &TempRoot, room: &str) {
    const LIMIT: &str = "reversible workspace settings only";
    let cwd = root.home();
    in_room(
        root,
        &cwd,
        &[
            "grant",
            "add",
            "--group",
            room,
            "--as",
            "colonel",
            "--to",
            "app-lieutenant",
            "--class",
            "design",
            "--workspace",
            "app",
            "--limit",
            LIMIT,
            "--source",
            "operator chat",
        ],
    );
    let opened = in_room(
        root,
        &cwd,
        &[
            "request",
            "open",
            "--group",
            room,
            "--as",
            "app-lieutenant",
            "--json",
            "--class",
            "design",
            "--record",
            "second-change",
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
    );
    let opened: serde_json::Value = serde_json::from_str(&opened).unwrap();
    let list = ["request", "list", "--group", room];
    for (columns, gone) in [
        (170, &[][..]),
        (155, &["OPTIONS"][..]),
        (138, &["OPTIONS", "RECOMMEND"][..]),
        (128, &["OPTIONS", "RECOMMEND", "GRANT"][..]),
        (110, &["OPTIONS", "RECOMMEND", "GRANT", "LIMIT"][..]),
    ] {
        let output = on_columns(root, &cwd, columns, &list);
        assert_eq!(left_out(&output.stderr), gone, "at {columns}");
    }
    let narrow = on_columns(root, &cwd, 80, &list);
    assert_eq!(
        left_out(&narrow.stderr),
        [
            "OPTIONS",
            "RECOMMEND",
            "SETTLED BY",
            "CHOICE",
            "GRANT",
            "LIMIT"
        ]
    );
    // `HOLDER` is empty in every row, so it goes without a notice.
    assert_eq!(
        headers(&narrow.stdout, "ID"),
        ["ID", "STATE", "CLASS", "ASK"]
    );
    let shown = in_room(
        root,
        &cwd,
        &[
            "request",
            "show",
            opened["id"].as_str().unwrap(),
            "--group",
            room,
        ],
    );
    for printed in [
        "a  Land",
        "b  Wait",
        "asker recommends a",
        "a, by app-lieutenant at",
        "(grant 1)",
        LIMIT,
    ] {
        assert!(shown.contains(printed), "{printed}: {shown}");
    }
    // A terminal that reports no width cuts nothing and leaves no column out.
    let unsized_terminal = on_columns(root, &cwd, 0, &list);
    assert_eq!(
        headers(&unsized_terminal.stdout, "ID"),
        [
            "ID",
            "STATE",
            "HOLDER",
            "CLASS",
            "ASK",
            "OPTIONS",
            "RECOMMEND",
            "SETTLED BY",
            "CHOICE",
            "GRANT",
            "LIMIT"
        ]
    );
    assert!(!unsized_terminal.stdout.contains('…'));
    assert!(left_out(&unsized_terminal.stderr).is_empty());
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
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["alpha", "beta", "gamma"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    for (sender, recipient, id, body, reply) in [
        ("alpha", "beta", "one", "first\nsecond", &[][..]),
        ("beta", "gamma", "two", "other", &["--re", "1"][..]),
    ] {
        let mut args = vec![
            "mail", "send", recipient, "--as", sender, "--group", room, "--id", id, "--body", body,
        ];
        args.extend_from_slice(reply);
        in_room(&root, &cwd, &args);
    }
    for (name, args, env) in [
        (
            "output/mail-log.txt",
            vec!["mail", "log", "--as", "general", "--group", room],
            &HUMAN[..],
        ),
        (
            "output/mail-log.json",
            vec!["mail", "log", "--as", "general", "--group", room, "--json"],
            &[][..],
        ),
        (
            "output/mail-log-threads.txt",
            vec![
                "mail",
                "log",
                "--as",
                "general",
                "--group",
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
                "general",
                "--group",
                room,
                "--threads",
                "--json",
            ],
            &[][..],
        ),
        (
            "output/mail-show.txt",
            vec!["mail", "show", "1", "--as", "beta", "--group", room],
            &HUMAN[..],
        ),
        (
            "output/mail-show.json",
            vec![
                "mail", "show", "2", "--as", "beta", "--group", room, "--json",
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
        "general",
        "--group",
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
        "mail", "show", &receipt, "--as", "general", "--group", room, "--json",
    ]);
    let shown = support::on_terminal(cmd);
    assert!(shown.status.success(), "{}", shown.stderr);
    let shown: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
    assert_eq!(shown["message"]["receipt"].to_string(), receipt);
    let read = |seat: &str, extra: &[&str]| {
        let mut args = vec!["mail", "log", "--as", seat, "--group", room, "--json"];
        args.extend_from_slice(extra);
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.current_dir(&cwd).args(&args);
        let result = support::on_terminal(cmd);
        assert!(result.status.success(), "{:?}", result.stderr);
        serde_json::from_str::<serde_json::Value>(&result.stdout).unwrap()
    };
    let store = formation_store::HomeStore::open(&root.home().join(".formation")).unwrap();
    let trial = formation_store::GroupId::try_new(room).unwrap();
    let presence = || {
        let snapshot = store.read().unwrap();
        let mailboxes = snapshot.group(&trial).unwrap().seats().mailboxes().unwrap();
        mailboxes
            .into_iter()
            .map(|seat| (seat.name, seat.seen))
            .collect::<Vec<_>>()
    };
    let before_presence = presence();
    let before_messages = read("general", &[]);

    assert_eq!(
        read("general", &[])["messages"].as_array().unwrap().len(),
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
        read("general", &["--with", "gamma"])["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        read("general", &["--limit", "1"])["messages"][0]["id"],
        "two"
    );
    assert_eq!(
        read("general", &["--since", "2100-01-01T00:00:00Z"])["messages"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let denied = in_room_env(
        &root,
        &cwd,
        &[],
        &["mail", "show", "2", "--as", "alpha", "--group", room],
    );
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("mail_forbidden"));
    let missing = in_room_env(
        &root,
        &cwd,
        &[],
        &["mail", "show", "999", "--as", "alpha", "--group", room],
    );
    assert!(String::from_utf8_lossy(&missing.stderr).contains("unknown_receipt"));
    assert_eq!(before_presence, presence());
    assert_eq!(before_messages, read("general", &[]));
    store
        .write_group(&trial, |tx| {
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
        read("general", &[])["messages"].as_array().unwrap().len(),
        50
    );
    let watches = read("general", &["--seat", "gamma", "--limit", "100"]);
    assert!(
        watches["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["watch_name"] == "probe-watch")
    );
    let no_watch = read("general", &["--no-watch", "--limit", "100"]);
    assert!(
        no_watch["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|message| message["watch_name"].is_null())
    );
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd)
        .args(["mail", "log", "--group", room, "--full", "--limit", "100"]);
    // Each line of a body keeps its indent under the header line.
    assert!(
        support::on_terminal(cmd)
            .stdout
            .contains("\n  probe\n  full\n")
    );
    // A watch's mail names the watch as its sender.
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd).args([
        "mail", "log", "--group", room, "--seat", "gamma", "--limit", "100",
    ]);
    let text = support::on_terminal(cmd).stdout;
    let row = text.lines().find(|row| row.ends_with("probe")).unwrap();
    assert!(row.contains("  watch probe-watch  "), "{row:?}");
}

#[cfg(unix)]
#[test]
fn mail_log_leaves_out_empty_and_optional_columns() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["formation-capt", "formation-chief"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    let send = |sender: &str, recipient: &str, id: &str, extra: &[&str]| {
        let mut args = vec![
            "mail",
            "send",
            recipient,
            "--as",
            sender,
            "--group",
            room,
            "--id",
            id,
            "--body",
            "A first line long enough that a narrow terminal has to cut it short",
        ];
        args.extend_from_slice(extra);
        in_room(&root, &cwd, &args);
    };
    send("formation-chief", "formation-capt", "ask", &[]);
    let log = ["mail", "log", "--as", "formation-chief", "--group", room];
    let threads = [
        "mail",
        "log",
        "--threads",
        "--as",
        "formation-chief",
        "--group",
        room,
    ];
    let flat_columns = ["RECEIPT", "TIME", "FROM", "TO", "STATE", "RE", "FIRST LINE"];
    let thread_columns = ["RECEIPT", "TIME", "SEATS", "COUNT", "STATE", "FIRST LINE"];
    let without = |gone: &[&str], columns: &[&'static str]| -> Vec<&'static str> {
        columns
            .iter()
            .copied()
            .filter(|name| !gone.contains(name))
            .collect()
    };

    // No envelope is a reply: `RE` goes without a notice, and stays where no width is known.
    let output = on_columns(&root, &cwd, 120, &log);
    assert_eq!(
        headers(&output.stdout, "RECEIPT"),
        without(&["RE"], &flat_columns)
    );
    assert!(left_out(&output.stderr).is_empty(), "{}", output.stderr);
    assert_every_column(&root, &cwd, &log, &flat_columns);

    send(
        "formation-capt",
        "formation-chief",
        "answer",
        &["--re", "1"],
    );
    let output = on_columns(&root, &cwd, 120, &log);
    assert_eq!(headers(&output.stdout, "RECEIPT"), flat_columns);

    for (columns, args, all, gone) in [
        (90, &log[..], &flat_columns[..], &[][..]),
        (80, &log[..], &flat_columns[..], &["RE"][..]),
        (76, &log[..], &flat_columns[..], &["STATE", "RE"][..]),
        (90, &threads[..], &thread_columns[..], &[][..]),
        (80, &threads[..], &thread_columns[..], &["STATE"][..]),
    ] {
        let output = on_columns(&root, &cwd, columns, args);
        assert_eq!(left_out(&output.stderr), gone, "at {columns}");
        assert_eq!(headers(&output.stdout, "RECEIPT"), without(gone, all));
        let header = output.stdout.lines().next().unwrap();
        let prose = header.find("FIRST LINE").unwrap();
        for row in output.stdout.lines().skip(1) {
            assert!(row.contains("formation-chief"), "{row}");
            let first_line: String = row.chars().skip(prose).collect();
            assert!(UnicodeWidthStr::width(first_line.as_str()) >= 20, "{row}");
            assert!(first_line.ends_with('…'), "{row}");
        }
    }
    assert_every_column(&root, &cwd, &threads, &thread_columns);
    // `mail show` prints the reply link and the state the narrow log leaves out.
    let show = [
        "mail",
        "show",
        "2",
        "--as",
        "formation-chief",
        "--group",
        room,
    ];
    let output = on_columns(&root, &cwd, 80, &show);
    assert!(
        output.stdout.contains("  stored  re #1  "),
        "{}",
        output.stdout
    );
}

#[cfg(unix)]
#[test]
fn mail_log_threads_keep_links_through_filtered_envelopes() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["alpha", "beta", "gamma"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    // Receipt 2 involves neither alpha nor the `--seat alpha` view, but it links 1 to 3.
    for (sender, recipient, id, body, reply) in [
        ("alpha", "beta", "one", "first\nsecond", None),
        ("beta", "gamma", "two", "middle", Some("1")),
        ("gamma", "alpha", "three", "last", Some("2")),
    ] {
        let mut args = vec![
            "mail", "send", recipient, "--as", sender, "--group", room, "--id", id, "--body", body,
        ];
        if let Some(reply) = reply {
            args.extend(["--re", reply]);
        }
        in_room(&root, &cwd, &args);
    }
    let threads = |seat: &str, extra: &[&str]| {
        let mut args = vec![
            "mail",
            "log",
            "--as",
            seat,
            "--group",
            room,
            "--threads",
            "--json",
        ];
        args.extend_from_slice(extra);
        // The admiral is the caller only on a terminal, so every view runs on one.
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.current_dir(&cwd).args(&args);
        let result = support::on_terminal(cmd);
        assert!(result.status.success(), "{:?}", result.stderr);
        serde_json::from_str::<serde_json::Value>(&result.stdout).unwrap()
    };
    let receipts = |thread: &serde_json::Value| -> Vec<i64> {
        thread["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["receipt"].as_i64().unwrap())
            .collect()
    };

    // Filtering by seat keeps receipts 1 and 3 in one thread: the omitted link still joins them.
    for shown in [
        threads("general", &["--seat", "alpha"]),
        // The caller's visibility omits receipt 2 the same way.
        threads("alpha", &[]),
    ] {
        assert_eq!(shown["total"], 1, "{shown}");
        assert_eq!(shown["truncated"], false, "{shown}");
        let thread = &shown["threads"][0];
        assert_eq!(receipts(thread), [1, 3], "{shown}");
        // The summary describes the two selected envelopes, not the three linked ones.
        assert_eq!(thread["count"], 2, "{shown}");
        assert_eq!(
            thread["seats"],
            serde_json::json!(["alpha", "beta", "gamma"])
        );
        assert_eq!(thread["first_line"], "first", "{shown}");
        assert_eq!(thread["latest"], thread["messages"][1]["sent"], "{shown}");
        assert_eq!(thread["state"], thread["messages"][1]["state"], "{shown}");
    }

    // The thread table agrees: one row for the thread, counting its two selected envelopes.
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.current_dir(&cwd)
        .args([
            "mail",
            "log",
            "--group",
            room,
            "--threads",
            "--seat",
            "alpha",
        ])
        .envs(HUMAN);
    let table = support::on_terminal(cmd).stdout;
    assert_eq!(table.lines().count(), 2, "{table}");
    assert!(
        table.lines().nth(1).unwrap().contains("alpha, beta, gamma"),
        "{table}"
    );

    // `mail show` for a selected envelope agrees with the thread view: receipt 2 stays out.
    let shown = in_room(
        &root,
        &cwd,
        &[
            "mail", "show", "1", "--as", "alpha", "--group", room, "--json",
        ],
    );
    let shown: serde_json::Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(
        shown["thread"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["receipt"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [1, 3],
        "{shown}"
    );
}

/// Every short time in `text` replaced with `00:00`: `HH:MM` for today,
/// `MM-DD HH:MM` for another day of its year, and `YYYY-MM-DD` for another
/// year. The date forms only replace a short stamp: `MM-DD HH:MM` anywhere,
/// and `YYYY-MM-DD` after ` at ` or on an `opened`/`updated` line, so a
/// literal such as `chief chat 2026-12-07` stays. `HH:MM` keeps its width;
/// the date forms collapse to `00:00` so the golden is stable across UTC
/// midnight and New Year.
fn redact_short_times(text: &str) -> String {
    let bytes = text.as_bytes();
    let is_mmdd_hhmm = |at: usize| {
        bytes.get(at..at + 11).is_some_and(|window| {
            window[..2].iter().all(u8::is_ascii_digit)
                && window[2] == b'-'
                && window[3..5].iter().all(u8::is_ascii_digit)
                && window[5] == b' '
                && window[6..8].iter().all(u8::is_ascii_digit)
                && window[8] == b':'
                && window[9..].iter().all(u8::is_ascii_digit)
        })
    };
    let is_ymd = |at: usize| {
        bytes.get(at..at + 10).is_some_and(|window| {
            window[..4].iter().all(u8::is_ascii_digit)
                && window[4] == b'-'
                && window[5..7].iter().all(u8::is_ascii_digit)
                && window[7] == b'-'
                && window[8..].iter().all(u8::is_ascii_digit)
        })
    };
    let is_time = |at: usize| {
        bytes.get(at..at + 5).is_some_and(|window| {
            window[..2].iter().all(u8::is_ascii_digit)
                && window[2] == b':'
                && window[3..].iter().all(u8::is_ascii_digit)
        })
    };
    let is_short_ymd = |at: usize| {
        if !is_ymd(at) {
            return false;
        }
        // `settled ... at YYYY-MM-DD` and `entered ... at YYYY-MM-DD`: the
        // leading space keeps `chat YYYY-MM-DD` out.
        if text[..at].ends_with(" at ") {
            return true;
        }
        let line_start = text[..at].rfind('\n').map_or(0, |index| index + 1);
        text[line_start..].starts_with("opened") || text[line_start..].starts_with("updated")
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(character) = text[at..].chars().next() {
        if is_mmdd_hhmm(at) {
            out.push_str("00:00");
            at += 11;
        } else if is_short_ymd(at) {
            out.push_str("00:00");
            at += 10;
        } else if is_time(at) {
            out.push_str("00:00");
            at += 5;
        } else {
            out.push(character);
            at += character.len_utf8();
        }
    }
    out
}

/// Short stamps stay `00:00` when settlement precedes the text view across
/// UTC midnight (same year) or New Year: one table-driven guard for the
/// three shapes `short_time` prints, which the `request_output` boundary
/// cannot prove without controlling the clock (STD-04 §R23).
#[test]
fn short_time_redaction_survives_utc_rollover() {
    for (before, after) in [
        // Same-year rollover: `MM-DD HH:MM` for another day of its year.
        (
            "opened    12-16 23:59, updated 12-16 23:59",
            "opened    00:00, updated 00:00",
        ),
        (
            "overturned a, by app-captain at 12-16 23:59 (grant catalog)",
            "overturned a, by app-captain at 00:00 (grant catalog)",
        ),
        (
            "settled   a, by app-captain at 12-16 00:00 (grant catalog)",
            "settled   a, by app-captain at 00:00 (grant catalog)",
        ),
        // Year-end rollover: `YYYY-MM-DD` for another year.
        (
            "opened    2026-12-31, updated 2026-12-31",
            "opened    00:00, updated 00:00",
        ),
        (
            "overturned a, by app-captain at 2026-12-31 (grant catalog)",
            "overturned a, by app-captain at 00:00 (grant catalog)",
        ),
        (
            "settled   a, by app-captain at 2025-12-31 (grant catalog)",
            "settled   a, by app-captain at 00:00 (grant catalog)",
        ),
        // Today stays `HH:MM`, collapsed to the same placeholder.
        (
            "opened    23:59, updated 00:01",
            "opened    00:00, updated 00:00",
        ),
    ] {
        assert_eq!(redact_short_times(before), after, "{before}");
    }
    // A literal date outside a short stamp is not a clock effect and stays.
    let literal = "source       chief chat 2026-12-07";
    assert_eq!(redact_short_times(literal), literal, "{literal}");
}

#[cfg(unix)]
#[test]
fn mail_log_rows_fit_the_width() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["chief", "worker"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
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
            "mail", "send", recipient, "--as", sender, "--group", room, "--id", id, "--body", body,
        ];
        args.extend_from_slice(reply);
        in_room(&root, &cwd, &args);
    }
    // Chief sent one envelope and received the other, and reads both through a pipe too.
    let log = ["mail", "log", "--as", "chief", "--group", room];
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
    // Flat `--full` through a pipe is the same document as the flat log without it.
    let mut args = log.to_vec();
    args.push("--full");
    assert_eq!(in_room(&root, &cwd, &args), in_room(&root, &cwd, &log));
    // Through a pipe the threaded view is the document `--json` gives, as the flat view is.
    let mut args = log.to_vec();
    args.push("--threads");
    let threads = in_room(&root, &cwd, &args);
    args.push("--json");
    assert_eq!(threads, in_room(&root, &cwd, &args));
    assert!(threads.contains(long), "{threads}");
}

/// Nonempty automatic output through a pipe is the document `--json` gives for
/// `mail log --threads`. Only a person gets the thread table.
#[cfg(unix)]
#[test]
fn mail_log_threads_piped_output_is_json() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = open_trial(&root);
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    for seat in ["chief", "captain"] {
        in_room(&root, &cwd, &["mail", "join", seat, "--group", room]);
    }
    let args = ["mail", "log", "--as", "chief", "--group", room, "--threads"];
    let notice = b"No matching mail threads in this group.\n";
    for (env, extra, expected) in [
        (&[][..], &[][..], &b""[..]),
        (&HUMAN[..], &[][..], &b""[..]),
        (
            &[][..],
            &["--json"][..],
            &b"{\"threads\":[],\"total\":0,\"truncated\":false}\n"[..],
        ),
    ] {
        let mut command = args.to_vec();
        command.extend_from_slice(extra);
        let output = in_room_env(&root, &cwd, env, &command);
        assert!(output.status.success(), "{command:?}: {:?}", output.stderr);
        assert_eq!(output.stdout, expected, "{command:?}");
        assert_eq!(output.stderr, notice, "{command:?}");
    }
    // Two unrelated envelopes make two threads, so `--limit 1` truncates the view.
    for id in ["first", "second"] {
        in_room(
            &root,
            &cwd,
            &[
                "mail", "send", "captain", "--id", id, "--body", id, "--group", room, "--as",
                "chief",
            ],
        );
    }
    for (limit, threads, truncated) in [(&[][..], 2, false), (&["--limit", "1"][..], 1, true)] {
        let mut args = vec!["mail", "log", "--as", "chief", "--group", room, "--threads"];
        args.extend_from_slice(limit);
        let piped = in_room(&root, &cwd, &args);
        let mut explicit = args.clone();
        explicit.push("--json");
        assert_eq!(piped, in_room(&root, &cwd, &explicit), "{limit:?}");
        let document: serde_json::Value = serde_json::from_str(&piped).unwrap();
        assert_eq!(document["threads"].as_array().unwrap().len(), threads);
        assert_eq!(document["total"], 2);
        assert_eq!(document["truncated"], truncated);

        let human = in_room_env(&root, &cwd, &HUMAN, &args);
        assert!(human.status.success(), "{:?}", human.stderr);
        let human = String::from_utf8(human.stdout).unwrap();
        assert!(human.starts_with("RECEIPT"), "{human}");
        let terminal = on_columns(&root, &cwd, 120, &args);
        assert!(
            terminal
                .stdout
                .lines()
                .next()
                .unwrap()
                .starts_with("RECEIPT"),
            "{}",
            terminal.stdout
        );
    }
}

#[test]
fn legacy_status_output_is_read_only() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let room = "status-room";
    let store = seed_legacy_room(
        &root,
        room,
        &["chief", "worker", "other"],
        &[
            ("chief", "worker", "one", "hello\nsecond line"),
            ("chief", "other", "two", "hello"),
        ],
    );
    let before = store.read().unwrap().seats().mailboxes().unwrap();
    let args = ["status", "--group", room, "--as", "worker"];
    let text = in_room(&root, &cwd, &args);
    let json = in_room(
        &root,
        &cwd,
        &["status", "--group", room, "--as", "worker", "--json"],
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
    // Each view's `recent` line shows its own newest message, so mask the
    // time printed on that line rather than one message's send time: two
    // messages sent either side of a minute boundary print different times.
    let normalize_status = |text: &str| {
        text.lines()
            .map(|line| match line.strip_prefix("recent    ") {
                Some(rest)
                    if rest.get(..5).is_some_and(|time| {
                        time.as_bytes()[2] == b':'
                            && time.bytes().filter(u8::is_ascii_digit).count() == 4
                    }) =>
                {
                    format!("recent    <time>{}\n", &rest[5..])
                }
                _ => format!("{line}\n"),
            })
            .collect::<String>()
    };
    let full = in_room(
        &root,
        &cwd,
        &["status", "--group", room, "--as", "worker", "--full"],
    );
    let recent = in_room(
        &root,
        &cwd,
        &["status", "--group", room, "--as", "chief", "--recent", "1"],
    );
    let hidden = in_room(
        &root,
        &cwd,
        &["status", "--group", room, "--as", "worker", "--recent", "0"],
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
        .check("output/status-legacy-full.txt", &normalize_status(&full))
        .unwrap();
    goldens
        .check(
            "output/status-legacy-recent.txt",
            &normalize_status(&recent),
        )
        .unwrap();
    goldens
        .check("output/status-legacy.txt", &normalize_status(&text))
        .unwrap();
    goldens
        .check("output/status-legacy.json", &redact_timestamps(&json))
        .unwrap();
}

#[test]
fn legacy_status_recent_rows_fit_the_width() {
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let room = "width-room";
    let long = ("chief", "worker", "long", LONG_BODY);
    seed_legacy_room(
        &root,
        room,
        &["chief", "worker"],
        &[("chief", "worker", "short", "hello"), long],
    );
    let args = ["status", "--group", room, "--as", "worker"];
    let piped = in_room(&root, &cwd, &args);
    let json = in_room(
        &root,
        &cwd,
        &["status", "--group", room, "--as", "worker", "--json"],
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
        .check(
            "output/status-legacy-width-pipe.txt",
            &normalize_width(&piped),
        )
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
                "output/status-legacy-width-terminal.txt",
                &normalize_width(&terminal.stdout),
            )
            .unwrap();
    }
}

#[test]
fn legacy_status_shows_control_characters_as_escapes_and_json_keeps_them() {
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = std::fs::canonicalize(root.home()).unwrap();
    let room = "control-room";
    let body = concat!(
        "a\u{1b}[31mred\u{1b}]0;title\u{7}b\rc\u{7f}d\u{9b}2Je\u{2028}f\u{2029}g\u{202e}h\n",
        "second line"
    );
    let shown = concat!(
        "a\\u{1b}[31mred\\u{1b}]0;title\\u{7}b\\rc\\u{7f}d\\u{9b}2Je",
        "\\u{2028}f\\u{2029}g\\u{202e}h"
    );
    seed_legacy_room(
        &root,
        room,
        &["chief", "worker"],
        &[
            ("chief", "worker", "controls", body),
            ("chief", "worker", "plain", "ordinary\nmultiline"),
        ],
    );
    let status = |extra: &[&str]| {
        let mut args = vec!["status", "--group", room, "--as", "worker"];
        args.extend_from_slice(extra);
        let out = in_room_env(&root, &cwd, &HUMAN, &args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let full = status(&["--full"]);
    // The escapes stay on the first row; the second line of the body sits under it.
    let rows = recent_rows(&full);
    assert!(rows[0].ends_with("ordinary"), "{full:?}");
    assert!(rows[1].ends_with("multiline  #2"), "{full:?}");
    assert!(rows[2].ends_with(shown), "{full:?}");
    assert!(rows[3].ends_with("second line  #1"), "{full:?}");
    assert!(!full.contains([
        '\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}', '\u{2028}', '\u{2029}', '\u{202e}'
    ]));
    // Without `--full` the first line carries the escapes, and a marker says more follows.
    let brief = status(&[]);
    assert!(brief.contains(&format!("{shown}…")), "{brief:?}");
    assert!(!brief.contains([
        '\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}', '\u{2028}', '\u{2029}', '\u{202e}'
    ]));
    // JSON output keeps the stored text.
    let json: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["status", "--group", room, "--as", "worker", "--json"],
    ))
    .unwrap();
    let stored = json["recent"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["id"] == "controls")
        .unwrap();
    assert_eq!(stored["body"], body);

    // A room given by path is shown with its controls escaped too, on the header's one line.
    let path = root.path().join("path\u{1b}[31m\u{202e}room\npart\tleaf");
    let path = path.to_str().unwrap();
    let store = formation_store::Store::create(std::path::Path::new(path)).unwrap();
    store
        .write(|tx| tx.seats().bind("chief", None).map(|_| ()))
        .unwrap();
    let out = in_room_env(
        &root,
        &cwd,
        &HUMAN,
        &["status", "--group", path, "--as", "chief"],
    );
    assert!(out.status.success(), "{out:?}");
    let shown = String::from_utf8(out.stdout).unwrap();
    let header = shown.lines().next().unwrap();
    assert!(
        header.contains(r"path\u{1b}[31m\u{202e}room\npart\tleaf (legacy), "),
        "{shown:?}"
    );
    assert!(!header.contains(['\u{1b}', '\u{202e}', '\t']), "{shown:?}");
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

/// `formation <args>` with stdout on an uncoloured terminal `columns` wide, where zero is a
/// terminal that reports no width. It succeeds, and no table line is wider than a known width.
#[cfg(unix)]
fn on_columns(
    root: &TempRoot,
    cwd: &std::path::Path,
    columns: u16,
    args: &[&str],
) -> support::OnTerminal {
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command
        .current_dir(cwd)
        .args(args)
        .env("NO_COLOR", "1")
        .env_remove("COLUMNS");
    let output = support::on_terminal_sized(command, columns);
    assert!(output.status.success(), "{args:?}: {}", output.stderr);
    if columns > 0 {
        // The `status` summary is a sentence above its table, not a table line.
        let table = output
            .stdout
            .lines()
            .filter(|line| !line.starts_with("room "));
        for line in table {
            let width = UnicodeWidthStr::width(line);
            assert!(width <= usize::from(columns), "{line:?} over {columns}");
        }
    }
    output
}

/// The column names of the table whose header line starts with `first`.
#[cfg(unix)]
fn headers<'a>(text: &'a str, first: &str) -> Vec<&'a str> {
    let header = text.lines().find(|line| line.starts_with(first)).unwrap();
    header
        .split("  ")
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect()
}

/// The columns stderr names as left out to fit the terminal, in table order.
#[cfg(unix)]
fn left_out(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("left out to fit the terminal: "))
        .flat_map(|names| names.split(", "))
        .collect()
}

/// A list with no known width, through a pipe or on a terminal that reports none, prints every
/// column, cuts nothing and says nothing is left out.
#[cfg(unix)]
fn assert_every_column(root: &TempRoot, cwd: &std::path::Path, args: &[&str], columns: &[&str]) {
    let piped = in_room_env(root, cwd, &[HUMAN[0], ("COLUMNS", "20")], args);
    assert!(piped.status.success(), "{piped:?}");
    let piped_stdout = String::from_utf8(piped.stdout).unwrap();
    let piped_stderr = String::from_utf8(piped.stderr).unwrap();
    let unsized_terminal = on_columns(root, cwd, 0, args);
    for (text, stderr) in [
        (piped_stdout, piped_stderr),
        (unsized_terminal.stdout, unsized_terminal.stderr),
    ] {
        assert_eq!(headers(&text, columns[0]), columns, "{text}");
        assert!(!text.contains('…'), "{text}");
        assert!(left_out(&stderr).is_empty(), "{stderr}");
    }
}

#[cfg(unix)]
fn assert_table_width(text: &str, width: usize, lines: usize) {
    assert_eq!(text.lines().count(), lines, "{text}");
    for line in text.lines() {
        assert!(UnicodeWidthStr::width(line) <= width, "{line}");
    }
}

#[test]
fn rank_and_unit_definitions_match_platoon_rules() {
    let ranks_out = run(&["rank", "list", "--json"], b"");
    assert!(ranks_out.status.success(), "{:?}", ranks_out.stderr);
    assert!(ranks_out.stderr.is_empty());
    let ranks_doc: serde_json::Value = serde_json::from_slice(&ranks_out.stdout).unwrap();
    let ranks = ranks_doc["ranks"].as_array().unwrap();
    let rank_names: Vec<_> = ranks
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        rank_names,
        vec![
            "general",
            "colonel",
            "major",
            "captain",
            "lieutenant",
            "sergeant",
            "private",
        ]
    );
    assert!(!rank_names.contains(&"aide"));

    // Verify human output for list and show.
    for args in [
        &["rank", "list"][..],
        &["rank", "show", "sergeant"][..],
        &["unit", "list"][..],
        &["unit", "show", "platoon"][..],
        &["rank", "list", "--json"][..],
        &["unit", "list", "--json"][..],
    ] {
        let out = run(args, b"");
        assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?}: {:?}", out.stderr);
        assert!(!out.stdout.is_empty(), "{args:?}");
    }

    // Reject aide, short forms, non-kind unit names, and `--group` on global definitions.
    for (args, expected_code, expected_status) in [
        (&["rank", "show", "aide", "--json"][..], "unknown_rank", 1),
        (&["rank", "show", "sgt", "--json"][..], "unknown_rank", 1),
        (&["unit", "show", "orbit", "--json"][..], "room_required", 1),
        (
            &["--group", "g-23", "rank", "list", "--json"][..],
            "group_not_supported",
            2,
        ),
        (
            &["--group", "g-23", "rank", "show", "sergeant", "--json"][..],
            "group_not_supported",
            2,
        ),
        (
            &["--group", "g-23", "unit", "list", "--json"][..],
            "group_not_supported",
            2,
        ),
        (
            &["--group", "g-23", "unit", "show", "platoon", "--json"][..],
            "group_not_supported",
            2,
        ),
    ] {
        let out = run(args, b"");
        assert_eq!(out.status.code(), Some(expected_status), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], expected_code, "{args:?}: {err}");
    }

    // Cross-check unit definitions from CLI output against the shared platoon validator.
    let units_out = run(&["unit", "list", "--json"], b"");
    assert!(units_out.status.success(), "{:?}", units_out.stderr);
    let units_doc: serde_json::Value = serde_json::from_slice(&units_out.stdout).unwrap();
    let units = units_doc["units"].as_array().unwrap();
    let unit_names: Vec<_> = units
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        unit_names,
        vec!["army-group", "battalion", "company", "platoon", "squad"]
    );

    let show_json = |args: &[&str]| -> serde_json::Value {
        let out = run(args, b"");
        assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
        serde_json::from_slice(&out.stdout).unwrap()
    };

    let general = show_json(&["rank", "show", "general", "--json"]);
    let colonel = show_json(&["rank", "show", "colonel", "--json"]);
    let major = show_json(&["rank", "show", "major", "--json"]);
    let sergeant = show_json(&["rank", "show", "sergeant", "--json"]);
    let private = show_json(&["rank", "show", "private", "--json"]);
    assert_eq!(general["human_operator"], true);
    assert_eq!(general["has_seat"], false);
    assert_eq!(colonel["has_seat"], true);
    assert_eq!(colonel["max_per_group"], 1);
    assert_eq!(major["advisory"], true);
    assert_eq!(major["reports_to"], serde_json::json!(["colonel"]));
    assert_eq!(sergeant["max_privates"], 2);
    assert_eq!(private["has_seat"], false);
    assert_eq!(private["counts_toward_squad_limit"], true);
    assert_eq!(private["inherits_platoon_provider"], true);

    let battalion = show_json(&["unit", "show", "battalion", "--json"]);
    let company = show_json(&["unit", "show", "company", "--json"]);
    let platoon = show_json(&["unit", "show", "platoon", "--json"]);
    let squad = show_json(&["unit", "show", "squad", "--json"]);
    assert_eq!(battalion["max_per_group"], 1);
    assert!(battalion["max_platoons"].is_null());
    assert_eq!(company["min_platoons"], 1);
    assert_eq!(company["max_platoons"], 5);
    assert_eq!(company["may_mix_providers"], true);
    assert_eq!(platoon["unique_repo"], true);
    assert_eq!(platoon["may_mix_providers"], false);
    assert_eq!(platoon["modes"], serde_json::json!(["attack", "defend"]));
    assert_eq!(squad["max_members"], 3);
    assert_eq!(squad["max_privates"], 2);
    assert_eq!(squad["may_mix_providers"], false);

    // Every published definition keeps model policy external and grants no routes.
    for entry in ranks.iter().chain(units.iter()) {
        assert_eq!(entry["model_policy"], "external");
        assert_eq!(entry["grants_routes"], false);
        let words: Vec<_> = entry
            .to_string()
            .to_ascii_lowercase()
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .map(ToOwned::to_owned)
            .collect();
        for model in ["sol", "opus", "neon", "luna", "terra", "haiku", "sonnet"] {
            assert!(
                !words.iter().any(|word| word == model),
                "unexpected hardcoded model {model}"
            );
        }
    }

    // Drive the core validator using the exact limits reported by the CLI JSON definitions.
    let company_max = usize::try_from(company["max_platoons"].as_u64().unwrap()).unwrap();
    let squad_max_privates = usize::try_from(squad["max_privates"].as_u64().unwrap()).unwrap();

    let mut sixth_company = vec![
        serde_json::json!({"id": "hq", "kind": "battalion"}),
        serde_json::json!({"id": "alpha", "kind": "company", "parent": "hq"}),
    ];
    for idx in 1..=(company_max + 1) {
        sixth_company.push(serde_json::json!({
            "id": format!("repo-{idx}"),
            "kind": "platoon",
            "parent": "alpha",
            "repo": format!("repo-{idx}"),
            "provider": if idx % 2 == 0 { "claude" } else { "codex" },
            "mode": "defend",
        }));
    }
    let sixth_bytes = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "units": sixth_company,
    }))
    .unwrap();
    let sixth_plan = formation_core::app::roster::decode_plan(&sixth_bytes).unwrap();
    assert!(formation_core::app::roster::validate_plan(&sixth_plan).is_err());

    let mut too_many_privates = Vec::new();
    for idx in 1..=(squad_max_privates + 1) {
        too_many_privates.push(serde_json::json!({"id": format!("helper-{idx}")}));
    }
    let private_bytes = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "units": [
            {"id": "hq", "kind": "battalion"},
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "hq",
                "repo": "orbit",
                "provider": "codex",
                "mode": "attack"
            },
            {"id": "sched", "kind": "squad", "parent": "orbit", "privates": too_many_privates},
        ],
    }))
    .unwrap();
    let private_plan = formation_core::app::roster::decode_plan(&private_bytes).unwrap();
    assert!(formation_core::app::roster::validate_plan(&private_plan).is_err());

    // Every reserved unit kind advertised by `unit list` is rejected as a planned unit ID.
    for reserved in unit_names {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "units": [
                {"id": "hq", "kind": "battalion"},
                {
                    "id": reserved,
                    "kind": "platoon",
                    "parent": "hq",
                    "repo": "orbit",
                    "provider": "codex",
                    "mode": "defend"
                },
            ],
        }))
        .unwrap();
        let plan = formation_core::app::roster::decode_plan(&bytes).unwrap();
        assert!(
            formation_core::app::roster::validate_plan(&plan).is_err(),
            "reserved unit kind {reserved} must be rejected"
        );
    }
}

fn seed_divided_legacy_room(root: &TempRoot, room: &str, stamp: i64, close: bool) {
    use formation_store::Store;

    let room_dir = root.home().join(".formation").join("rooms").join(room);
    let store = Store::create(&room_dir).unwrap();
    let roster_bytes = serde_json::to_vec(&serde_json::json!({
        "version": 3,
        "workspaces": {
            "orbit": {"selector": "ws:orbit", "repo": "orbit", "base": "agent-main"},
            "web": {"selector": "ws:web", "repo": "web", "base": "main"},
        },
        "seats": [
            {
                "name": "0-chief-core",
                "role": "chief",
                "host": "codex-desktop",
                "workspace": null,
                "model": "sol",
                "effort": "high",
                "record": "core-rec",
                "reports_to": null,
            },
            {
                "name": "0-chief-web",
                "role": "chief",
                "host": "claude-desktop",
                "workspace": null,
                "model": "opus",
                "effort": "high",
                "record": "web-rec",
                "reports_to": null,
            },
            {
                "name": "0-aide",
                "role": "aide",
                "host": "claude-desktop",
                "workspace": null,
                "model": "sonnet",
                "effort": "medium",
                "record": null,
                "reports_to": "0-chief-core",
            },
            {
                "name": "0-advisor",
                "role": "advisor",
                "host": "codex-desktop",
                "workspace": null,
                "model": "sol",
                "effort": "high",
                "record": null,
                "reports_to": "0-chief-core",
            },
            {
                "name": "orbit-0-capt",
                "role": "captain",
                "host": "codex-desktop",
                "workspace": "orbit",
                "model": "sol",
                "effort": "medium",
                "record": null,
                "reports_to": "0-chief-core",
            },
            {
                "name": "orbit-sgt-1",
                "role": "sergeant",
                "host": "codex-desktop",
                "workspace": "orbit",
                "model": "sol",
                "effort": "medium",
                "record": null,
                "reports_to": "orbit-0-capt",
            },
            {
                "name": "web-0-capt",
                "role": "captain",
                "host": "claude-desktop",
                "workspace": "web",
                "model": "opus",
                "effort": "medium",
                "record": null,
                "reports_to": "0-chief-web",
            },
            {
                "name": "web-sentry",
                "role": "sentry",
                "host": "headless",
                "workspace": "web",
                "model": null,
                "effort": null,
                "record": null,
                "reports_to": "web-0-capt",
            },
        ],
        "routes": [
            {"from": "orbit-0-capt", "to": "0-chief-core"},
            {"from": "orbit-sgt-1", "to": "orbit-0-capt"},
            {"from": "web-0-capt", "to": "0-chief-web"},
        ],
    }))
    .unwrap();
    let roster = formation_store::decode(&roster_bytes).unwrap();
    store
        .write(|tx| {
            tx.roster().apply(&roster, stamp, Some("0-chief-core"))?;
            tx.seats().bind("0-chief-core", None)?;
            tx.seats().touch("0-chief-core", stamp + 10)?;
            tx.seats().bind("0-chief-web", None)?;
            tx.seats().touch("0-chief-web", stamp + 12)?;
            tx.seats().bind("orbit-0-capt", None)?;
            tx.seats().touch("orbit-0-capt", stamp + 15)?;
            if close {
                tx.close_room(stamp + 60, "0-chief-core")?;
            }
            Ok(())
        })
        .unwrap();
}

fn seed_home_group(
    root: &TempRoot,
    id: &str,
    attempt: &str,
    stamp: i64,
    seats_json: serde_json::Value,
    workspaces_json: serde_json::Value,
) -> formation_store::HomeStore {
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupIdentityRequest, OpenGroup, OpeningAttempt,
    };
    use formation_store::{GroupId, HomeStore};

    let home = HomeStore::create(&root.home().join(".formation")).unwrap();
    let group_id = GroupId::try_new(id).unwrap();
    let opening_attempt = OpeningAttempt::try_new(attempt).unwrap();
    home.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &opening_attempt,
        identity: GroupIdentityRequest::Local(Some(&group_id)),
        title: Some("Platoon shift"),
        actor: Some("colonel"),
        reason: "open group fixture",
        at: stamp,
        affected_ids: &[],
        evidence_refs: &[],
    })
    .unwrap();
    let roster_bytes = serde_json::to_vec(&serde_json::json!({
        "version": 3,
        "workspaces": workspaces_json,
        "seats": seats_json,
        "routes": [],
    }))
    .unwrap();
    let roster = formation_store::decode(&roster_bytes).unwrap();
    home.write_group(&group_id, |tx| {
        tx.roster().apply(&roster, stamp + 5, Some("colonel"))?;
        Ok(())
    })
    .unwrap();
    home
}

fn default_home_seats(orbit_model: &str, orbit_effort: &str) -> serde_json::Value {
    serde_json::json!([
        {
            "name": "colonel",
            "role": "chief",
            "host": "codex-desktop",
            "workspace": null,
            "model": "sol",
            "effort": "high",
            "record": "shift-rec",
            "reports_to": null,
        },
        {
            "name": "orbit-lt",
            "role": "lieutenant",
            "host": "codex-desktop",
            "workspace": "orbit",
            "model": orbit_model,
            "effort": orbit_effort,
            "record": null,
            "reports_to": "colonel",
        },
        {
            "name": "orbit-sgt-1",
            "role": "sergeant",
            "host": "codex-desktop",
            "workspace": "orbit",
            "model": "sol",
            "effort": "medium",
            "record": null,
            "reports_to": "orbit-lt",
        },
        {
            "name": "scribe-lt",
            "role": "lieutenant",
            "host": "codex-desktop",
            "workspace": "scribe",
            "model": "sol",
            "effort": "high",
            "record": null,
            "reports_to": "colonel",
        },
    ])
}

#[test]
fn group_reads_legacy_divided_and_new_groups_without_conversion() {
    use formation_store::GroupId;
    use formation_store::contract::{CloseGroup, GroupCloseKind, GroupTransition};

    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = root.home();
    let stamp = 946_684_800;

    seed_divided_legacy_room(&root, "legacy-div", stamp, true);
    let home = seed_home_group(
        &root,
        "g-23",
        "att-g-23",
        stamp + 120,
        default_home_seats("sol", "high"),
        serde_json::json!({
            "orbit": {"selector": "ws:orbit", "repo": "orbit", "base": "agent-main"},
            "scribe": {"selector": "ws:scribe", "repo": "scribe", "base": "main"},
        }),
    );
    let g23 = GroupId::try_new("g-23").unwrap();
    home.write_group(&g23, |tx| {
        tx.seats().bind_at("orbit-lt", None, stamp + 130)?;
        tx.seats().touch("orbit-lt", stamp + 130)?;
        Ok(())
    })
    .unwrap();

    // Place a decoy directory under groups/; membership must never be scanned from disk.
    let decoy = cwd.join(".formation/groups/decoy-folder/artifacts/a1");
    std::fs::create_dir_all(&decoy).unwrap();
    std::fs::write(decoy.join("note.txt"), b"not a group").unwrap();

    // Golden JSON outputs (using deterministic fixed timestamps).
    let list_json = in_room(&root, &cwd, &["group", "list", "--json"]);
    goldens
        .check("output/group-list.json", &redact_timestamps(&list_json))
        .unwrap();
    let list_doc: serde_json::Value = serde_json::from_str(&list_json).unwrap();
    let ids: Vec<_> = list_doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["g-23", "legacy-div"]);
    assert!(!ids.contains(&"decoy-folder"));

    let show_json = in_room(&root, &cwd, &["group", "show", "g-23", "--json"]);
    goldens
        .check("output/group-show.json", &redact_timestamps(&show_json))
        .unwrap();

    let units_json = in_room(
        &root,
        &cwd,
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
    );
    goldens
        .check("output/unit-list.json", &redact_timestamps(&units_json))
        .unwrap();

    // Legacy divided fixture retains original ranks, IDs and closure in JSON and human views.
    let legacy_json = in_room(&root, &cwd, &["group", "show", "legacy-div", "--json"]);
    let legacy: serde_json::Value = serde_json::from_str(&legacy_json).unwrap();
    assert_eq!(legacy["source"], "legacy_room");
    assert_eq!(legacy["format_version"], 1);
    assert_eq!(legacy["status"], "closed");
    assert_eq!(legacy["closed_by"], "0-chief-core");
    assert!(legacy["close_kind"].is_null());
    let legacy_roles: Vec<_> = legacy["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| {
            (
                seat["name"].as_str().unwrap(),
                seat["role"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(legacy_roles.contains(&("0-chief-core", "chief")));
    assert!(legacy_roles.contains(&("0-chief-web", "chief")));
    assert!(legacy_roles.contains(&("0-aide", "aide")));
    assert!(legacy_roles.contains(&("0-advisor", "advisor")));
    assert!(legacy_roles.contains(&("orbit-0-capt", "captain")));
    assert!(legacy_roles.contains(&("web-sentry", "sentry")));

    let legacy_human = in_room_env(&root, &cwd, &HUMAN, &["group", "show", "legacy-div"]);
    assert!(legacy_human.status.success(), "{:?}", legacy_human.stderr);
    let legacy_text = String::from_utf8(legacy_human.stdout).unwrap();
    for expected in [
        "legacy-div",
        "(legacy), closed",
        "closed",
        "0-chief-core",
        "0-chief-web",
        "chief",
        "aide",
        "advisor",
        "captain",
        "sentry",
    ] {
        assert!(legacy_text.contains(expected), "{expected}: {legacy_text}");
    }

    // Human views for group list and new group show, plus unit list --deployed.
    let list_human = in_room_env(&root, &cwd, &HUMAN, &["group", "list"]);
    assert!(list_human.status.success(), "{:?}", list_human.stderr);
    let list_text = String::from_utf8(list_human.stdout).unwrap();
    assert!(list_text.contains("g-23"), "{list_text}");
    assert!(list_text.contains("legacy-div"), "{list_text}");
    assert!(!list_text.contains("decoy-folder"), "{list_text}");

    let g23_human = in_room_env(&root, &cwd, &HUMAN, &["group", "show", "g-23"]);
    assert!(g23_human.status.success(), "{:?}", g23_human.stderr);
    let g23_text = String::from_utf8(g23_human.stdout).unwrap();
    for expected in ["g-23", "home, rev 1", "active", "orbit-lt", "lieutenant"] {
        assert!(g23_text.contains(expected), "{expected}: {g23_text}");
    }

    let units_human = in_room_env(
        &root,
        &cwd,
        &HUMAN,
        &["unit", "list", "--deployed", "--group", "g-23"],
    );
    assert!(units_human.status.success(), "{:?}", units_human.stderr);
    let units_text = String::from_utf8(units_human.stdout).unwrap();
    assert!(units_text.contains("orbit"), "{units_text}");
    assert!(units_text.contains("scribe"), "{units_text}");
    assert!(units_text.contains("orbit-lt"), "{units_text}");

    // Suspended and incomplete-closed home groups retain full lifecycle metadata.
    let _ = seed_home_group(
        &root,
        "g-susp",
        "att-g-susp",
        stamp + 200,
        default_home_seats("sol", "high"),
        serde_json::json!({}),
    );
    let g_susp = GroupId::try_new("g-susp").unwrap();
    home.write(|tx| {
        tx.groups().suspend(
            &g_susp,
            &GroupTransition {
                expected_revision: 1,
                actor: Some("colonel"),
                reason: "operator hold",
                at: stamp + 210,
                affected_ids: &[],
                evidence_refs: &[],
            },
        )?;
        Ok(())
    })
    .unwrap();
    let susp_json: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["group", "show", "g-susp", "--json"],
    ))
    .unwrap();
    assert_eq!(susp_json["status"], "suspended");
    assert_eq!(susp_json["suspended_reason"], "operator hold");
    assert_eq!(susp_json["revision"], 2);

    let successors = vec!["colonel-next".to_owned()];
    home.write(|tx| {
        tx.groups().close(
            &g_susp,
            &CloseGroup {
                expected_revision: 2,
                kind: GroupCloseKind::Incomplete,
                actor: Some("colonel"),
                reason: "handoff open",
                successors: &successors,
                at: stamp + 220,
                affected_ids: &[],
                evidence_refs: &[],
            },
        )?;
        Ok(())
    })
    .unwrap();
    let closed_json: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["group", "show", "g-susp", "--json"],
    ))
    .unwrap();
    assert_eq!(closed_json["status"], "closed");
    assert_eq!(closed_json["close_kind"], "incomplete");
    assert_eq!(
        closed_json["close_successors"],
        serde_json::json!(["colonel-next"])
    );
    let closed_human = in_room_env(&root, &cwd, &HUMAN, &["group", "show", "g-susp"]);
    let closed_text = String::from_utf8(closed_human.stdout).unwrap();
    assert!(closed_text.contains("incomplete"), "{closed_text}");
    assert!(closed_text.contains("colonel-next"), "{closed_text}");

    // Status filter works across both sources.
    let closed_only: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["group", "list", "--status", "closed", "--json"],
    ))
    .unwrap();
    let closed_ids: Vec<_> = closed_only["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    assert_eq!(closed_ids, vec!["g-susp", "legacy-div"]);

    // Unknown targets and invalid flag combinations are rejected.
    for (args, expected_code, expected_status) in [
        (
            &["group", "show", "missing", "--json"][..],
            "group_not_found",
            1,
        ),
        (
            &["unit", "show", "missing", "--group", "g-23", "--json"][..],
            "unknown_unit",
            1,
        ),
        (
            &["unit", "list", "--deployed", "--group", "missing", "--json"][..],
            "group_not_found",
            1,
        ),
        (
            &["group", "list", "--group", "g-23", "--json"][..],
            "group_not_supported",
            2,
        ),
        (
            &["group", "show", "g-23", "--group", "legacy-div", "--json"][..],
            "group_selector_conflict",
            2,
        ),
    ] {
        let out = in_room_env(&root, &cwd, &[], args);
        assert_eq!(out.status.code(), Some(expected_status), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], expected_code, "{args:?}: {err}");
    }
}

#[test]
fn unit_show_distinguishes_kind_from_instance_and_24_reads_write_nothing() {
    use formation_store::{GroupId, Store};

    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = root.home();
    let stamp = 946_684_800;

    seed_divided_legacy_room(&root, "legacy-div", stamp, true);
    let home = seed_home_group(
        &root,
        "g-23",
        "att-g-23",
        stamp + 60,
        default_home_seats("sol", "high"),
        serde_json::json!({
            "orbit": {"selector": "ws:orbit", "repo": "orbit", "base": "agent-main"},
        }),
    );
    let g23 = GroupId::try_new("g-23").unwrap();
    let legacy_store = Store::open(&cwd.join(".formation/rooms/legacy-div")).unwrap();

    // `unit show platoon` returns the definition; `unit show orbit` returns the instance.
    let kind_json: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["unit", "show", "platoon", "--json"],
    ))
    .unwrap();
    assert_eq!(kind_json["name"], "platoon");
    assert_eq!(kind_json["echelon"], 2);
    assert_eq!(kind_json["commander"], "lieutenant");

    let instance_json: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["unit", "show", "orbit", "--group", "g-23", "--json"],
    ))
    .unwrap();
    assert_eq!(instance_json["id"], "orbit");
    assert_eq!(instance_json["group"], "g-23");
    assert_eq!(instance_json["commander"], "orbit-lt");
    assert_eq!(instance_json["commander_role"], "lieutenant");
    assert_eq!(instance_json["parent"], "colonel");
    assert_eq!(instance_json["repo"], "orbit");
    assert_eq!(instance_json["member_count"], 2);
    assert_eq!(instance_json["grants_authority"], false);
    assert_eq!(instance_json["grants_routes"], false);

    // Human output also distinguishes the kind definition from the deployed instance.
    let instance_human = in_room_env(
        &root,
        &cwd,
        &HUMAN,
        &["unit", "show", "orbit", "--group", "g-23"],
    );
    assert!(
        instance_human.status.success(),
        "{:?}",
        instance_human.stderr
    );
    let instance_text = String::from_utf8(instance_human.stdout).unwrap();
    assert!(
        instance_text.contains("unit          orbit"),
        "{instance_text}"
    );
    assert!(
        instance_text.contains("group         g-23"),
        "{instance_text}"
    );
    assert!(instance_text.contains("orbit-lt"), "{instance_text}");

    // A reserved kind takes no group.
    let kind_with_group = in_room_env(
        &root,
        &cwd,
        &[],
        &["unit", "show", "platoon", "--group", "g-23", "--json"],
    );
    assert_eq!(kind_with_group.status.code(), Some(2));
    let err: serde_json::Value = serde_json::from_slice(&kind_with_group.stderr).unwrap();
    assert_eq!(err["code"], "group_not_supported");

    // Record baseline state before 24 repeated reads.
    let snap_before = home.read_strict().unwrap();
    let history_before = snap_before.groups().history(&g23).unwrap().len();
    let audit_before = snap_before
        .group(&g23)
        .unwrap()
        .audit()
        .list()
        .unwrap()
        .len();
    let seats_before = snap_before.group(&g23).unwrap().seats().list().unwrap();
    let legacy_before = legacy_store
        .read_strict()
        .unwrap()
        .seats()
        .presence()
        .unwrap();
    let files_before = room_files(&cwd.join(".formation"));

    for _ in 0..24 {
        let _ = in_room(&root, &cwd, &["group", "list", "--json"]);
        let _ = in_room(&root, &cwd, &["group", "show", "g-23", "--json"]);
        let _ = in_room(&root, &cwd, &["group", "show", "legacy-div", "--json"]);
        let _ = in_room(
            &root,
            &cwd,
            &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        );
        let _ = in_room(
            &root,
            &cwd,
            &["unit", "show", "orbit", "--group", "g-23", "--json"],
        );
        let _ = in_room(&root, &cwd, &["unit", "show", "platoon", "--json"]);
    }

    let snap_after = home.read_strict().unwrap();
    assert_eq!(
        snap_after.groups().history(&g23).unwrap().len(),
        history_before
    );
    assert_eq!(
        snap_after
            .group(&g23)
            .unwrap()
            .audit()
            .list()
            .unwrap()
            .len(),
        audit_before
    );
    assert_eq!(
        snap_after.group(&g23).unwrap().seats().list().unwrap(),
        seats_before
    );
    assert_eq!(
        legacy_store
            .read_strict()
            .unwrap()
            .seats()
            .presence()
            .unwrap(),
        legacy_before
    );
    assert_eq!(room_files(&cwd.join(".formation")), files_before);
}

#[test]
fn group_reads_interleave_identical_local_ids_dedupe_migrated_and_refuse_ambiguity() {
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupIdentityRequest, OpenGroup, OpeningAttempt,
    };
    use formation_store::{GroupId, Store};

    let root = TempRoot::new("FORMATION").unwrap();
    let cwd = root.home();
    let stamp = 946_684_800;

    // Two groups with identical local seat IDs and unit ID (`orbit`).
    let home = seed_home_group(
        &root,
        "g-alpha",
        "att-alpha",
        stamp,
        default_home_seats("alpha-model", "high"),
        serde_json::json!({
            "orbit": {"selector": "ws:alpha", "repo": "orbit-alpha", "base": "main"},
        }),
    );
    let _ = seed_home_group(
        &root,
        "g-beta",
        "att-beta",
        stamp + 10,
        default_home_seats("beta-model", "low"),
        serde_json::json!({
            "orbit": {"selector": "ws:beta", "repo": "orbit-beta", "base": "dev"},
        }),
    );
    let alpha = GroupId::try_new("g-alpha").unwrap();
    let beta = GroupId::try_new("g-beta").unwrap();
    home.write_group(&alpha, |tx| {
        tx.seats().bind_at("orbit-lt", None, stamp + 20)?;
        tx.seats().touch("orbit-lt", stamp + 20)?;
        Ok(())
    })
    .unwrap();
    home.write_group(&beta, |tx| {
        tx.seats().bind_at("orbit-lt", None, stamp + 25)?;
        tx.seats().retire("orbit-lt", 1, stamp + 30)?;
        Ok(())
    })
    .unwrap();

    // Interleave reads across both groups and assert complete isolation.
    let alpha_unit: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["unit", "show", "orbit", "--group", "g-alpha", "--json"],
    ))
    .unwrap();
    let beta_unit: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["unit", "show", "orbit", "--group", "g-beta", "--json"],
    ))
    .unwrap();
    let alpha_group: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["group", "show", "g-alpha", "--json"],
    ))
    .unwrap();
    let beta_group: serde_json::Value = serde_json::from_str(&in_room(
        &root,
        &cwd,
        &["group", "show", "g-beta", "--json"],
    ))
    .unwrap();
    assert_eq!(alpha_unit["repo"], "orbit-alpha");
    assert_eq!(beta_unit["repo"], "orbit-beta");
    let find_seat = |group: &serde_json::Value, name: &str| {
        group["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|seat| seat["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(find_seat(&alpha_group, "orbit-lt")["model"], "alpha-model");
    assert!(find_seat(&alpha_group, "orbit-lt")["retired_at"].is_null());
    assert_eq!(find_seat(&beta_group, "orbit-lt")["model"], "beta-model");
    assert!(!find_seat(&beta_group, "orbit-lt")["retired_at"].is_null());

    // Migrated interim singleton group with matching id/attempt/origin is shown ONCE.
    let rooms_dir = cwd.join(".formation/rooms");
    let attempts_dir = cwd.join(".formation/attempts");
    let g_mig = GroupId::try_new("g-mig").unwrap();
    let att_mig = OpeningAttempt::try_new("att-mig").unwrap();
    let _ = Store::open_group(
        &rooms_dir,
        &attempts_dir,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &att_mig,
            identity: GroupIdentityRequest::Local(Some(&g_mig)),
            title: Some("Old copy"),
            actor: Some("colonel"),
            reason: "singleton open",
            at: stamp + 40,
            affected_ids: &[],
            evidence_refs: &[],
        },
    )
    .unwrap();
    home.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &att_mig,
        identity: GroupIdentityRequest::Local(Some(&g_mig)),
        title: Some("Home copy"),
        actor: Some("colonel"),
        reason: "migrated",
        at: stamp + 45,
        affected_ids: &[],
        evidence_refs: &[],
    })
    .unwrap();
    let list_doc: serde_json::Value =
        serde_json::from_str(&in_room(&root, &cwd, &["group", "list", "--json"])).unwrap();
    let mig_entries: Vec<_> = list_doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["id"] == "g-mig")
        .collect();
    assert_eq!(mig_entries.len(), 1, "{list_doc}");
    assert_eq!(mig_entries[0]["source"], "home_group");
    assert_eq!(mig_entries[0]["title"], "Home copy");

    // Case 1: Legacy room colliding with home group ID is refused as ambiguous.
    seed_divided_legacy_room(&root, "g-alpha", stamp + 50, true);
    for args in [
        &["group", "list", "--json"][..],
        &["group", "show", "g-alpha", "--json"][..],
    ] {
        let out = in_room_env(&root, &cwd, &[], args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let err: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "ambiguous_group_id", "{args:?}: {err}");
    }

    // Case 2: Singleton group with matching group_id but conflicting opening_attempt.
    let amb_root = TempRoot::new("FORMATION").unwrap();
    let amb_cwd = amb_root.home();
    let amb_home = seed_home_group(
        &amb_root,
        "g-att",
        "att-home",
        stamp,
        default_home_seats("sol", "high"),
        serde_json::json!({}),
    );
    let _ = amb_home;
    let g_att = GroupId::try_new("g-att").unwrap();
    let att_other = OpeningAttempt::try_new("att-other").unwrap();
    let _ = Store::open_group(
        &amb_cwd.join(".formation/rooms"),
        &amb_cwd.join(".formation/attempts"),
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &att_other,
            identity: GroupIdentityRequest::Local(Some(&g_att)),
            title: Some("Conflicting copy"),
            actor: Some("colonel"),
            reason: "conflict",
            at: stamp + 5,
            affected_ids: &[],
            evidence_refs: &[],
        },
    )
    .unwrap();
    let out = in_room_env(
        &amb_root,
        &amb_cwd,
        &[],
        &["group", "show", "g-att", "--json"],
    );
    assert_eq!(out.status.code(), Some(1));
    let err: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "ambiguous_group_id", "{err}");

    // Case 3: Corrupt formation.sqlite3 propagates error instead of falling back to rooms/.
    let corrupt_root = TempRoot::new("FORMATION").unwrap();
    let corrupt_cwd = corrupt_root.home();
    seed_divided_legacy_room(&corrupt_root, "legacy-only", stamp, false);
    std::fs::write(
        corrupt_cwd.join(".formation/formation.sqlite3"),
        b"not sqlite",
    )
    .unwrap();
    let out = in_room_env(
        &corrupt_root,
        &corrupt_cwd,
        &[],
        &["group", "show", "legacy-only", "--json"],
    );
    assert_ne!(
        out.status.code(),
        Some(0),
        "must not fall back on corrupt home DB"
    );
}

#[test]
fn a_damaged_archive_does_not_hide_other_groups() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.home().join(".formation/rooms/archived-fixture");
    for directory in [
        root.home().join(".formation"),
        root.home().join(".formation/rooms"),
        room,
    ] {
        std::fs::create_dir(&directory).unwrap();
        std::fs::set_permissions(
            &directory,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
    }
    let room = root.home().join(".formation/rooms/archived-fixture");
    let store = formation_store::Store::create(&room).unwrap();
    store.write(|tx| tx.close_room(20, "chief")).unwrap();
    let key = import(&root.home().join(".formation"), "archived-fixture");

    // A second archive verifies, but its first join time cannot be summarized.
    let unsummarized = root.home().join(".formation/rooms/bad-stamp");
    std::fs::create_dir(&unsummarized).unwrap();
    std::fs::set_permissions(
        &unsummarized,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    formation_store::Store::create(&unsummarized)
        .unwrap()
        .write(|tx| tx.close_room(20, "chief"))
        .unwrap();
    append_unparseable_join(&root, &unsummarized);
    import(&root.home().join(".formation"), "bad-stamp");

    // An unimported room with the same bad stamp is no archive, and it stays local too.
    let unimported = root.home().join(".formation/rooms/unimported-stamp");
    std::fs::create_dir(&unimported).unwrap();
    std::fs::set_permissions(
        &unimported,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    formation_store::Store::create(&unimported)
        .unwrap()
        .write(|tx| tx.close_room(20, "chief"))
        .unwrap();
    append_unparseable_join(&root, &unimported);

    // Each bad room stays local: other groups list, and an archive's history stays refused.
    let duty = root.home().join(".formation/duty.toml");
    std::fs::write(&duty, "[duty.global]\n").unwrap();
    std::fs::set_permissions(&duty, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let mut add = root.command(env!("CARGO_BIN_EXE_formation"));
    add.args(["group", "add", "--attempt", "live"])
        .args(["--scribe-id", "g-23", "--json"]);
    let plan = include_bytes!("../../../examples/plan.json");
    let added = support::output_with_input(&mut add, root.path(), plan);
    assert!(added.status.success(), "{added:?}");
    let archive = root
        .home()
        .join(".formation/imports")
        .join(&key)
        .join("inbox.sqlite3");
    std::fs::OpenOptions::new()
        .append(true)
        .open(archive)
        .unwrap()
        .write_all(b"damage")
        .unwrap();
    let inspect = |args: &[&str]| {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.arg("group").args(args);
        support::output_with_input(&mut command, root.path(), b"")
    };
    for filter in [&["--status", "active"][..], &[]] {
        let output = inspect(&[&["list", "--json"], filter].concat());
        assert!(output.status.success(), "{filter:?}: {output:?}");
        let listing: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let groups = listing["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 1, "{filter:?}: {listing}");
        assert_eq!(groups[0]["id"], "g-23", "{filter:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "formation: could not read legacy group archived-fixture: \
             historical backup database failed integrity verification\n\
             formation: could not read legacy group bad-stamp: \
             group `bad-stamp` has an invalid opening timestamp\n\
             formation: could not read legacy group unimported-stamp: \
             group `unimported-stamp` has an invalid opening timestamp\n",
            "{filter:?}"
        );
    }
    let output = inspect(&["show", "archived-fixture", "--json"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "room_import_refused", "{error}");
    // A named read reports the recorded time as it is; only the listing needs to parse it.
    let output = inspect(&["show", "bad-stamp", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(shown["opened_at"], "not-a-time");
    let output = inspect(&["show", "unimported-stamp", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(shown["opened_at"], "not-a-time");
}

/// Append a `mail join` audit event with an unparseable time, which the typed audit API refuses.
fn append_unparseable_join(root: &TempRoot, room: &std::path::Path) {
    let mut corrupt = root.command("python3");
    corrupt
        .args([
            "-I",
            "-c",
            "import sqlite3, sys; db = sqlite3.connect(sys.argv[1]); \
             db.execute('INSERT INTO audit(event) VALUES(?)', (sys.argv[2],)); db.commit()",
        ])
        .arg(room.join("inbox.sqlite3"))
        .arg(r#"{"at":"not-a-time","command":"mail join","status":"success"}"#);
    let corrupted = support::output_with_input(&mut corrupt, root.path(), b"");
    assert!(corrupted.status.success(), "{corrupted:?}");
}

/// Import the closed `room` through the store, as `group import` did, and return its fingerprint.
fn import(home: &std::path::Path, room: &str) -> String {
    let preview = formation_store::HomeStore::preview_room_import(home, room, 30).unwrap();
    formation_store::HomeStore::create(home)
        .unwrap()
        .import_room(&formation_store::contract::import::ImportRoom {
            room,
            fingerprint: &preview.fingerprint,
            evidence: &[],
            at: 30,
        })
        .unwrap();
    preview.fingerprint
}

#[test]
fn imported_singleton_room_alias_reads_the_pinned_archive() {
    use formation_store::contract::{
        CloseGroup, GROUP_FORMAT_VERSION, GroupCloseKind, GroupIdentityRequest, OpenGroup,
    };
    use formation_store::{GroupId, OpeningAttempt, Store};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    let rooms = home.join("rooms");
    let id = GroupId::try_new("logical-group").unwrap();
    let attempt = OpeningAttempt::try_new("alias-fixture").unwrap();
    let args = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Local(Some(&id)),
        title: Some("Pinned historical title"),
        actor: Some("old-colonel"),
        reason: "fixture open",
        at: 10,
        affected_ids: &[],
        evidence_refs: &[],
    };
    let (source, _) = Store::open_group(&rooms, &home.join("attempts"), &args).unwrap();
    source
        .write_group(|tx| {
            tx.group().close(&CloseGroup {
                expected_revision: 1,
                kind: GroupCloseKind::Verified,
                actor: Some("old-colonel"),
                reason: "fixture close",
                successors: &[],
                at: 20,
                affected_ids: &[],
                evidence_refs: &[],
            })
        })
        .unwrap();
    std::fs::rename(rooms.join("logical-group"), rooms.join("g-1")).unwrap();
    let run = |args: &[&str]| {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.args(args);
        let out = support::output_with_input(&mut cmd, root.path(), b"");
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    import(&home, "g-1");
    std::fs::rename(rooms.join("g-1"), root.path().join("kept-source")).unwrap();
    let by_id = run(&["group", "show", "logical-group", "--json"]);
    let by_alias = run(&["group", "show", "g-1", "--json"]);
    assert_eq!(by_alias, by_id);
    assert_eq!(by_alias["title"], "Pinned historical title");
    assert_eq!(by_alias["source"], "singleton_group");
    let listing = run(&["group", "list", "--json"]);
    assert_eq!(listing["groups"].as_array().unwrap().len(), 1);

    let home_store = formation_store::HomeStore::open(&home).unwrap();
    let reserved = GroupId::try_new("g-1").unwrap();
    let new = OpeningAttempt::try_new("after-import").unwrap();
    let explicit = OpenGroup {
        opening_attempt: &new,
        identity: GroupIdentityRequest::Scribe(&reserved),
        ..args
    };
    let refused = home_store.open_group(&explicit).unwrap_err();
    assert_eq!(refused.code(), "group_identity_conflict");
    let explicit_local = OpenGroup {
        identity: GroupIdentityRequest::Local(Some(&reserved)),
        ..explicit
    };
    assert_eq!(
        home_store.open_group(&explicit_local).unwrap_err().code(),
        "group_identity_conflict",
    );
    let local = OpenGroup {
        identity: GroupIdentityRequest::Local(None),
        ..explicit
    };
    assert_ne!(home_store.open_group(&local).unwrap().record().id, reserved);
    assert_eq!(run(&["group", "show", "g-1", "--json"]), by_id);
}

#[test]
fn group_close_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let duty = home.join("duty.toml");
    std::fs::write(&duty, "[duty.global]\n").unwrap();
    std::fs::set_permissions(&duty, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let run = |args: &[&str], input: &[u8]| {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        let output = support::output_with_input(&mut command, root.path(), input);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    run(
        &[
            "group",
            "add",
            "--attempt",
            "close",
            "--scribe-id",
            "g-23",
            "--json",
        ],
        include_bytes!("../../../examples/plan.json"),
    );
    run(
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
        b"",
    );
    run(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    let inventory = root.path().join("close.json");
    std::fs::write(
        &inventory,
        br#"{
            "admission_fence": {"id":"close-fence", "owner":"external-owner"},
            "reconciled": true,
            "active_writers": [],
            "evidence": [],
            "outstanding": []
        }"#,
    )
    .unwrap();
    let saved = evidence::save(&home, "g-23", "0-colonel", None, &inventory, Some(2));
    let key = saved.as_str();
    // Exercise the same CLI wire shape through the idempotent read of a prior archive.
    let store = formation_store::HomeStore::open(&home).unwrap();
    let id = formation_store::GroupId::try_new("g-23").unwrap();
    store
        .close_group(
            &id,
            &formation_store::contract::CloseGroup {
                expected_revision: 2,
                kind: formation_store::contract::GroupCloseKind::Verified,
                actor: Some("general"),
                reason: "verified close",
                successors: &[],
                at: 0,
                affected_ids: &[],
                evidence_refs: &[key.to_owned()],
            },
            Duration::ZERO,
        )
        .unwrap();
    let mut close = run(
        &[
            "group",
            "close",
            "g-23",
            "--revision",
            "2",
            "--inventory",
            key,
            "--confirm",
            "--json",
        ],
        b"",
    );
    close["closure"]["at"] = serde_json::json!(0);
    close["evidence"][0] = serde_json::json!("ARTIFACT");
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let rendered = format!("{}\n", serde_json::to_string_pretty(&close).unwrap());
    goldens.assert("output/group-close.json", &rendered);
}

#[test]
fn status_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let duty = home.join("duty.toml");
    std::fs::write(&duty, "[duty.global]\n").unwrap();
    std::fs::set_permissions(&duty, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let run = |args: &[&str], input: &[u8]| {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args).env("FORMATION_FORMAT", "human");
        let output = support::output_with_input(&mut command, root.path(), input);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    run(
        &[
            "group",
            "add",
            "--attempt",
            "status",
            "--scribe-id",
            "g-23",
            "--json",
        ],
        include_bytes!("../../../examples/plan.json"),
    );
    run(
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
        b"",
    );
    let args = [
        "status",
        "--group",
        "g-23",
        "--as",
        "0-colonel",
        "--after-revision",
        "1",
    ];
    let human = run(&args, b"");
    let mut json = args.to_vec();
    json.push("--json");
    let machine = run(&json, b"");
    let rendered =
        serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(&machine).unwrap())
            .unwrap();
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    goldens.assert("output/status.json", &format!("{rendered}\n"));
    goldens.assert("output/status.txt", &human);
}

#[test]
fn group_handoff_output() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let duty = home.join("duty.toml");
    std::fs::write(&duty, "[duty.global]\n").unwrap();
    std::fs::set_permissions(&duty, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let run = |session: Option<&str>, args: &[&str], input: &[u8]| {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        if let Some(session) = session {
            command.env("CODEX_THREAD_ID", session);
        }
        let output = support::output_with_input(&mut command, root.path(), input);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    run(
        None,
        &[
            "group",
            "add",
            "--attempt",
            "handoff",
            "--scribe-id",
            "g-23",
            "--json",
        ],
        include_bytes!("../../../examples/plan.json"),
    );
    let session = Some("handoff-golden-session");
    run(
        session,
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    run(
        session,
        &[
            "group",
            "handoff",
            "g-23",
            "--unit",
            "orbit",
            "--write",
            "--revision",
            "0",
            "--json",
        ],
        b"The candidate is verified and recorded.\n",
    );
    let mut view = run(
        session,
        &["group", "handoff", "g-23", "--unit", "orbit", "--json"],
        b"",
    );
    view["drafts"][0]["at"] = serde_json::json!("<timestamp>");
    view["units"][0]["created_at"] = serde_json::json!("<timestamp>");
    view["occupants"][0]["at"] = serde_json::json!("<timestamp>");
    let rendered = format!("{}\n", serde_json::to_string_pretty(&view).unwrap());
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    goldens.assert("output/group-handoff.json", &rendered);

    // The text form keeps every body line, whatever its shape, behind the quote marker.
    run(
        session,
        &[
            "group",
            "handoff",
            "g-23",
            "--unit",
            "orbit",
            "--write",
            "--revision",
            "1",
            "--json",
        ],
        "The candidate is verified.\nCheck\u{2028}notes\u{202e} kept\n\n\
         Colonel summary revision 2 by 0-colonel\n  evidence g-23/none\n"
            .as_bytes(),
    );
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command
        .args(["group", "handoff", "g-23"])
        .args(["--unit", "orbit"])
        .env("CODEX_THREAD_ID", "handoff-golden-session")
        .env("FORMATION_FORMAT", "human");
    let output = support::output_with_input(&mut command, root.path(), b"");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    goldens.assert(
        "output/group-handoff.txt",
        &String::from_utf8(output.stdout).unwrap(),
    );
}
