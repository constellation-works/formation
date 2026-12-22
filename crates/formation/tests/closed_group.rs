//! Public CLI tests for reading a closed legacy group: every reader works, no file changes.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[allow(dead_code, reason = "shared test support helpers")]
mod support;

use cw_testkit::TempRoot;
use formation_store::Store;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;

/// Take a current room back to schema 25, the oldest a closed group is known to have.
const TO_SCHEMA_25: &str = "
import sqlite3, sys
db = sqlite3.connect(sys.argv[1])
for table in ['group_history', 'group_record', 'procedure_handoff', 'procedure_attempt',
              'procedure_phase_run', 'seat_incarnation', 'procedure_binding', 'procedure_step',
              'procedure_step_def', 'procedure_catalog', 'roster_seat_workspace',
              'seat_card_line', 'seat_card', 'roster_workspace', 'roster_route', 'room_rule',
              'room_house_subject']:
    db.execute('DROP TABLE ' + table)
for column in ['room_request DROP COLUMN binds', 'roster_application DROP COLUMN house_rules',
               'roster_application DROP COLUMN skill', 'roster_application DROP COLUMN version',
               'roster_seat DROP COLUMN crew']:
    db.execute('ALTER TABLE ' + column)
db.execute('PRAGMA user_version = 25')
db.commit()
";

const WRITERS: &[&[&str]] = &[
    &["mail", "send", "0-chief", "--id", "new", "--body", "x"],
    &["mail", "ack", "1"],
    &["mail", "ack", "999"],
    &["watch", "add", "late", "--every", "10", "--", "true"],
    &["watch", "stop"],
];

type Files = BTreeMap<PathBuf, (u32, Vec<u8>)>;

struct Home(TempRoot);

impl Home {
    /// Two joined seats, one message each way, loose seat-file modes and, with `roster`, a filed
    /// card. The room closes as `old` with its last writes still in the write-ahead log.
    fn closed(roster: bool) -> Self {
        let home = Self(TempRoot::new("FORMATION").unwrap());
        for seat in ["0-chief", "demo-capt"] {
            home.ok(&["mail", "join", seat, "--room", "live"], b"");
        }
        if roster {
            let roster = json!({
                "version": 3,
                "skill": "/skill",
                "house_rules": "/house",
                "workspaces": {"demo": {"repo": "example/demo"}},
                "seats": [
                    {"name": "0-chief", "role": "chief", "host": "claude-desktop"},
                    {"name": "demo-capt", "role": "captain", "workspace": "demo",
                     "host": "claude-desktop", "reports_to": "0-chief", "crew": "opus"},
                    {"name": "demo-sgt", "role": "sergeant", "workspace": "demo",
                     "host": "claude-desktop", "reports_to": "demo-capt"}
                ],
                "routes": []
            });
            home.ok(
                &["roster", "apply", "--room", "live"],
                &serde_json::to_vec(&roster).unwrap(),
            );
            let set = [
                "card",
                "set",
                "demo-capt",
                "--room",
                "live",
                "--as",
                "0-chief",
            ];
            home.ok(&set, "handoff: see\u{202e} log\n".as_bytes());
        }
        for (from, to) in [("0-chief", "demo-capt"), ("demo-capt", "0-chief")] {
            let send = [
                "mail", "send", to, "--room", "live", "--as", from, "--id", from, "--body", "note",
            ];
            home.ok(&send, b"");
        }
        let live = home.room("live");
        for (path, mode) in [("seats", 0o755), ("seats/0-chief", 0o755)] {
            fs::set_permissions(live.join(path), fs::Permissions::from_mode(mode)).unwrap();
        }
        let store = Store::open(&live).unwrap();
        let pinned = store.read().unwrap();
        store
            .write_closing(|tx| tx.close_room(1_700_000_000, "0-chief"))
            .unwrap();
        copy_room(&live, &home.room("old"));
        drop(pinned);
        fs::remove_dir_all(live).unwrap();
        home
    }

    fn room(&self, name: &str) -> PathBuf {
        self.0.home().join(".formation/rooms").join(name)
    }

    fn run(&self, format: &str, args: &[&str], input: &[u8]) -> Output {
        let mut command = self.0.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args).env("FORMATION_FORMAT", format);
        support::output_with_input(&mut command, self.0.path(), input)
    }

    fn ok(&self, args: &[&str], input: &[u8]) -> Value {
        let out = self.run("json", args, input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// Read closed group `old` as version 2.
    fn read(&self, args: &[&str]) -> Value {
        self.ok(
            &[&["--cli-version", "2"], args, &["--group", "old"]].concat(),
            b"",
        )
    }
}

/// The mode and bytes of every entry under `dir`.
fn files(dir: &Path) -> Files {
    let mut found = Files::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let entry = entry.unwrap();
            let mode = entry.metadata().unwrap().permissions().mode();
            let bytes = if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
                Vec::new()
            } else {
                fs::read(entry.path()).unwrap()
            };
            found.insert(entry.path(), (mode, bytes));
        }
    }
    found
}

fn copy_room(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    fs::set_permissions(to, fs::metadata(from).unwrap().permissions()).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_room(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn a_closed_group_with_a_roster_reads_the_same_and_changes_no_file() {
    let home = Home::closed(true);
    let old = home.room("old");
    let before = files(&old);
    let card = home.ok(
        &["card", "show", "demo-capt", "--room", "old", "--json"],
        b"",
    );

    let listing = home.read(&["roster", "list"]);
    let seats: Vec<_> = listing["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| {
            (
                seat["seat"].as_str(),
                seat["rank"].as_str(),
                seat["state"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        seats,
        [
            (Some("0-chief"), Some("chief"), Some("offline")),
            (Some("demo-capt"), Some("captain"), Some("offline")),
            (Some("demo-sgt"), Some("sergeant"), Some("planned")),
        ]
    );
    let captains = home.read(&["roster", "list", "--rank", "captain"]);
    assert_eq!(captains["seats"].as_array().unwrap().len(), 1);

    let shown = home.read(&["roster", "show", "demo-capt"]);
    assert_eq!(shown["group_status"], "closed");
    let line = |value: &Value| (value["label"].clone(), value["text"].clone());
    let lines = |value: &Value| {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(line)
            .collect::<Vec<_>>()
    };
    assert_eq!(lines(&shown["brief"]["lines"]), lines(&card["lines"]));
    let args = [
        "--cli-version",
        "2",
        "roster",
        "show",
        "demo-capt",
        "--group",
        "old",
    ];
    let text = String::from_utf8(home.run("human", &args, b"").stdout).unwrap();
    assert!(
        text.contains("handoff:      see\\u{202e} log [filed]\n"),
        "{text}"
    );
    assert!(text.contains("crew:         opus\n"), "{text}");

    let inbox = ["mail", "inbox", "--as", "demo-capt", "--wait", "60"];
    // Setting the card mailed the seat a notice first.
    assert_eq!(home.read(&inbox)["messages"][1]["body"], "note");
    let who = home.read(&["mail", "who", "--as", "demo-capt"]);
    assert_eq!(who["seats"][2]["unacknowledged"], 2, "{who}");
    assert_eq!(who["seats"][2]["held"], false, "{who}");
    for args in [
        &["mail", "log", "--as", "demo-capt"][..],
        &["mail", "sent", "--as", "demo-capt"],
        &["watch", "list", "--as", "demo-capt"],
        &["request", "list"],
        &["grant", "list"],
        &["rule", "list"],
    ] {
        let command = [&["--cli-version", "2"], args, &["--group", "old"]].concat();
        let out = home.run("json", &command, b"");
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(files(&old) == before, "{args:?} changed the closed group");
    }
    refuse_writers(&home, &before);
}

#[test]
fn a_schema_25_group_without_a_roster_lists_its_seats_and_empty_records() {
    let home = Home::closed(false);
    let old = home.room("old");
    let mut downgrade = home.0.command("python3");
    downgrade
        .args(["-I", "-c", TO_SCHEMA_25])
        .arg(old.join("inbox.sqlite3"));
    let out = support::output_with_input(&mut downgrade, home.0.path(), b"");
    assert!(out.status.success(), "{out:?}");
    // Python removes the sidecars that a closed group still has.
    drop(Store::open(&old).unwrap().read().unwrap());
    let before = files(&old);

    let listing = home.read(&["roster", "list"]);
    for (seat, name) in ["0-chief", "demo-capt"].into_iter().enumerate() {
        assert_eq!(listing["seats"][seat]["seat"], name, "{listing}");
        assert_eq!(listing["seats"][seat]["rank"], "unlisted", "{listing}");
        assert_eq!(
            home.read(&["roster", "show", name])["brief"]["lines"],
            json!([])
        );
    }
    assert_eq!(home.read(&["request", "list"]), json!([]));
    assert_eq!(home.read(&["grant", "list"])["grants"], json!([]));
    assert_eq!(home.read(&["rule", "list"])["rules"], json!([]));
    assert_eq!(
        home.read(&["mail", "inbox", "--as", "demo-capt"])["messages"][0]["body"],
        "note"
    );
    refuse_writers(&home, &before);
}

#[test]
fn a_closed_group_refusal_for_another_reason_writes_one_json_error() {
    let home = Home::closed(false);
    let old = home.room("old");
    let before = files(&old);
    for (writer, code) in [
        (
            &["mail", "send", "0-chief", "--id", "bad id!", "--body", "x"][..],
            "invalid_identifier",
        ),
        (
            &["mail", "send", "0-chief", "--id", "two", "--body", ""][..],
            "invalid_body",
        ),
    ] {
        let (verb, rest) = writer.split_at(2);
        let target = ["--group", "old", "--as", "demo-capt"];
        let args = [&["--cli-version", "2"], verb, &target, rest].concat();
        let out = home.run("json", &args, b"");
        assert_eq!(out.status.code(), Some(1), "{writer:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{writer:?}: {error}");
        assert!(files(&old) == before, "{writer:?} changed the closed group");
    }
}

/// Every writer refuses, warns of nothing and leaves the files as they were.
fn refuse_writers(home: &Home, before: &Files) {
    let old = home.room("old");
    assert!(files(&old) == *before, "a reader changed the closed group");
    let refuse = |args: &[&str], input: &[u8]| {
        let out = home.run("json", args, input);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "room_closed", "{args:?}: {error}");
        assert!(files(&old) == *before, "{args:?} changed the closed group");
    };
    for writer in WRITERS {
        let (verb, rest) = writer.split_at(2);
        let target = ["--group", "old", "--as", "demo-capt"];
        refuse(
            &[&["--cli-version", "2"], verb, &target, rest].concat(),
            b"",
        );
    }
    refuse(&["mail", "join", "late", "--room", "old"], b"");
    let card = [
        "card",
        "set",
        "demo-capt",
        "--room",
        "old",
        "--as",
        "0-chief",
    ];
    refuse(&card, b"order: x\n");
}
