//! Public CLI tests for reading a closed legacy group: every reader works, no file changes.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[path = "support/legacy_room.rs"]
mod legacy_room;
#[allow(dead_code, reason = "shared test support helpers")]
mod support;

use cw_testkit::TempRoot;
use formation_store::Store;
use formation_store::contract::{CardLine, Request, RequestOption, RequestState};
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

/// Take a schema 25 room back to schema 23, whose messages carry no reply link.
const TO_SCHEMA_23: &str = "
import sqlite3, sys
db = sqlite3.connect(sys.argv[1])
db.execute('ALTER TABLE messages DROP COLUMN reply_to')
db.execute('PRAGMA user_version = 23')
db.commit()
";

/// Move every row from the write-ahead log into the main file, as a clean close does.
const FOLD_LOG: &str = "
import sqlite3, sys
db = sqlite3.connect(sys.argv[1])
assert db.execute('PRAGMA wal_checkpoint(TRUNCATE)').fetchone()[0] == 0
db.close()
";

const WRITERS: &[&[&str]] = &[
    &["watch", "run"],
    &["grant", "revoke", "1"],
    &["request", "pass", "req-1"],
    &["request", "carry", "--from", "old"],
    &["mail", "send", "0-chief", "--id", "new", "--body", "x"],
    &["mail", "ack", "1"],
    &["mail", "ack", "999"],
    &["watch", "add", "late", "--every", "10", "--", "true"],
    &["watch", "stop"],
];

type Files = BTreeMap<PathBuf, (u32, Vec<u8>)>;

struct Home(TempRoot);

impl Home {
    /// The fixture room with loose seat-file modes and, with `roster`, a filed card. It closes as
    /// `old` with its last writes still in the write-ahead log.
    fn closed(roster: bool) -> Self {
        let home = Self(TempRoot::new("FORMATION").unwrap());
        let live = home.room("live");
        let store = legacy_room::create(&live, roster);
        for seat in ["0-chief", "demo-capt"] {
            store.seat_dir(seat).unwrap();
        }
        if roster {
            let line = CardLine {
                position: 1,
                label: "handoff".to_owned(),
                text: "see\u{202e} log".to_owned(),
            };
            store
                .write(|tx| {
                    tx.cards().stamp("demo-capt", 1_699_999_200, "0-chief")?;
                    tx.cards().set("demo-capt", &line)?;
                    tx.requests().insert(&waiting_request())
                })
                .unwrap();
        }
        for path in ["seats", "seats/0-chief"] {
            fs::set_permissions(live.join(path), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let pinned = store.read().unwrap();
        legacy_room::close(&store);
        copy_room(&live, &home.room("old"));
        drop(pinned);
        fs::remove_dir_all(live).unwrap();
        home
    }

    fn room(&self, name: &str) -> PathBuf {
        self.0.home().join(".formation/rooms").join(name)
    }

    /// Run Python `script` on the database of `old`.
    fn python(&self, script: &str) {
        let mut python = self.0.command("python3");
        python
            .args(["-I", "-c", script])
            .arg(self.room("old").join("inbox.sqlite3"));
        let out = support::output_with_input(&mut python, self.0.path(), b"");
        assert!(out.status.success(), "{out:?}");
    }

    /// Leave `old` as a clean close does: the main file alone, with no log or index beside it.
    fn fold_log(&self) {
        self.python(FOLD_LOG);
        for name in ["inbox.sqlite3-wal", "inbox.sqlite3-shm"] {
            let path = self.room("old").join(name);
            if path.exists() {
                fs::remove_file(path).unwrap();
            }
        }
    }

    /// Take or give back write permission on every entry of `old`.
    fn set_writable(&self, writable: bool) {
        let old = self.room("old");
        for (path, (mode, _)) in files(&old).into_iter().chain([(old, (0o700, Vec::new()))]) {
            let mode = if writable {
                mode | 0o200
            } else {
                mode & !0o222
            };
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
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

    /// Read closed group `old`.
    fn read(&self, args: &[&str]) -> Value {
        self.ok(&[args, &["--group", "old"]].concat(), b"")
    }
}

/// A request the chief passed up, open and held by `admiral`.
fn waiting_request() -> Request {
    let at = time::OffsetDateTime::UNIX_EPOCH;
    let option = |label: &str| RequestOption {
        label: label.to_owned(),
        text: "text".to_owned(),
    };
    Request {
        id: "old-r1".to_owned(),
        asker: "0-chief".to_owned(),
        class: "design".to_owned(),
        workspace: "all".to_owned(),
        binds: vec!["all".to_owned()],
        record: "task".to_owned(),
        ask: "Which?".to_owned(),
        options: vec![option("a"), option("b")],
        recommendation: "a".to_owned(),
        blocking: false,
        opened_at: at,
        updated_at: at,
        state: RequestState::Open {
            holder: Some("admiral".to_owned()),
        },
        advice: Vec::new(),
        overturned: Vec::new(),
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
    assert_reads_and_refusals(&Home::closed(true));
}

/// SQLite would create both companions again on an ordinary read.
#[test]
fn a_closed_group_without_a_log_reads_the_same_and_gains_no_file() {
    let home = Home::closed(true);
    home.fold_log();
    assert_eq!(files(&home.room("old")).len(), 4);
    assert_reads_and_refusals(&home);
    home.set_writable(false);
    assert_reads_and_refusals(&home);
    home.set_writable(true);
}

#[test]
fn an_open_request_carries_out_of_a_closed_legacy_group_and_leaves_it_unchanged() {
    for folded in [false, true] {
        let home = Home::closed(true);
        if folded {
            home.fold_log();
        }
        let before = files(&home.room("old"));
        support::staffed::apply(
            &home.0.home().join(".formation"),
            "new",
            &json!({"seats": [{"name": "0-colonel", "role": "colonel"}]}),
        );
        let mut carry = home.0.command(env!("CARGO_BIN_EXE_formation"));
        carry.args([
            "request", "carry", "--from", "old", "--group", "new", "--json",
        ]);
        let out = support::on_terminal(carry);
        assert!(out.status.success(), "folded {folded}: {}", out.stderr);
        let listed = home.ok(&["request", "list", "--group", "new"], b"");
        assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(listed[0]["id"], "old-r1", "{listed}");
        assert_eq!(listed[0]["holder"], "general", "{listed}");
        assert_eq!(listed[0]["asker"], "0-chief", "{listed}");
        assert!(files(&home.room("old")) == before, "folded {folded}");
    }
}

fn assert_reads_and_refusals(home: &Home) {
    let old = home.room("old");
    let before = files(&old);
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
    let lines: Vec<_> = shown["brief"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            let field = |name: &str| line[name].as_str().unwrap().to_owned();
            (field("label"), field("source"), field("text"))
        })
        .collect();
    let line = |label: &str, source: &str, text: &str| {
        (label.to_owned(), source.to_owned(), text.to_owned())
    };
    assert_eq!(
        lines,
        [
            line("skill", "group", "/skill"),
            line("house rules", "group", "/house"),
            line("group / room", "group", "old"),
            line("crew", "group", "opus"),
            line("workspace", "group", "demo"),
            line("repo", "group", "example/demo"),
            line("reports to", "group", "0-chief"),
            line("may message", "group", "none"),
            line("settles", "group", "ship (demo); land (demo)"),
            line(
                "rules",
                "group",
                "`formation rule list --seat demo-capt` (0 rules)"
            ),
            line("handoff", "filed", "see\u{202e} log"),
        ]
    );
    let args = ["roster", "show", "demo-capt", "--group", "old"];
    let text = String::from_utf8(home.run("human", &args, b"").stdout).unwrap();
    assert!(
        text.contains("handoff:      see\\u{202e} log [filed]\n"),
        "{text}"
    );
    assert!(text.contains("crew:         opus\n"), "{text}");

    // `admiral` is the operator's name here, and `general` nobody's.
    for (name, code) in [("admiral", 0), ("demo-capt", 0), ("general", 1)] {
        let args = ["request", "list", "--group", "old", "--waiting", name];
        let out = home.run("json", &args, b"");
        assert_eq!(out.status.code(), Some(code), "{name}: {out:?}");
        let text = if code == 0 { &out.stdout } else { &out.stderr };
        let answer: Value = serde_json::from_slice(text).unwrap();
        if code == 0 {
            let waiting = usize::from(name == "admiral");
            assert_eq!(
                answer.as_array().unwrap().len(),
                waiting,
                "{name}: {answer}"
            );
        } else {
            assert_eq!(answer["code"], "unknown_seat", "{answer}");
        }
    }

    let inbox = ["mail", "inbox", "--as", "demo-capt", "--wait", "60"];
    assert_eq!(home.read(&inbox)["messages"][0]["body"], "note");
    let who = home.read(&["mail", "who", "--as", "demo-capt"]);
    assert_eq!(who["seats"][2]["unacknowledged"], 1, "{who}");
    assert_eq!(who["seats"][2]["held"], false, "{who}");
    for args in [
        &["mail", "log", "--as", "demo-capt"][..],
        &["mail", "sent", "--as", "demo-capt"],
        &["watch", "list", "--as", "demo-capt"],
        &["status", "--as", "demo-capt"],
        &["group", "handoff"],
        &["group", "show"],
        &["request", "list"],
        &["grant", "list"],
        &["rule", "list"],
    ] {
        let command = [args, &["--group", "old"]].concat();
        let out = home.run("json", &command, b"");
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(files(&old) == before, "{args:?} changed the closed group");
    }
    refuse_writers(home, &before);
}

#[test]
fn a_schema_25_group_without_a_roster_lists_its_seats_and_empty_records() {
    let home = Home::closed(false);
    let old = home.room("old");
    home.python(TO_SCHEMA_25);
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

/// Mail from before replies were linked reads as one thread per message.
#[test]
fn a_schema_23_group_reads_each_message_as_its_own_thread() {
    let home = Home::closed(false);
    home.python(TO_SCHEMA_25);
    home.python(TO_SCHEMA_23);
    home.fold_log();
    let before = files(&home.room("old"));
    let log = home.read(&["mail", "log", "--threads", "--as", "demo-capt"]);
    assert_eq!(log["total"], 2, "{log}");
    for thread in log["threads"].as_array().unwrap() {
        assert_eq!(thread["count"], 1, "{log}");
        assert_eq!(thread["messages"][0]["reply_to"], Value::Null, "{log}");
    }
    assert!(files(&home.room("old")) == before);
}

#[test]
fn a_refused_write_on_a_closed_group_prints_one_json_object() {
    let home = Home::closed(false);
    let old = home.room("old");
    let before = files(&old);
    for (id, body) in [("bad id!", "x"), ("two", ""), ("two", "x")] {
        let out = home.run(
            "json",
            &[
                "mail",
                "send",
                "0-chief",
                "--group",
                "old",
                "--as",
                "demo-capt",
                "--id",
                id,
                "--body",
                body,
            ],
            b"",
        );
        assert_eq!(out.status.code(), Some(1), "{id}: {out:?}");
        assert!(out.stdout.is_empty(), "{id}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "legacy_read_only", "{error}");
        assert!(files(&old) == before, "{id} changed the closed group");
    }
}

/// Unreleased builds kept one group in a room's database. It must not read as an empty room.
#[test]
fn a_room_that_holds_a_group_record_is_refused_and_unchanged() {
    let home = Home::closed(true);
    home.python(
        "import sqlite3, sys; db = sqlite3.connect(sys.argv[1]); \
         db.execute(\"INSERT INTO group_record(singleton, group_id, id_origin, format_version, \
         revision, opening_attempt, lifecycle, opened_at, updated_at) \
         VALUES(1, 'g-old', 'local', 2, 1, 'one', 'active', 1, 1)\"); db.commit()",
    );
    let old = home.room("old");
    let before = files(&old);
    for args in [
        &["group", "show", "old"][..],
        &["mail", "log", "--group", "old", "--as", "demo-capt"],
        &["request", "list", "--group", "old"],
        &["grant", "list", "--group", "old"],
        &["status", "--group", "old"],
    ] {
        let out = home.run("json", args, b"");
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "interim_group", "{args:?}: {error}");
    }
    let listed = home.run("json", &["group", "list"], b"");
    assert!(listed.status.success(), "{listed:?}");
    let listing: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listing["groups"], serde_json::json!([]));
    assert!(
        String::from_utf8_lossy(&listed.stderr).contains("could not read legacy group old"),
        "{listed:?}"
    );
    assert!(files(&old) == before, "a read changed the room");
}

/// Every writer refuses, warns of nothing and leaves the files as they were.
fn refuse_writers(home: &Home, before: &Files) {
    let old = home.room("old");
    assert!(files(&old) == *before, "a reader changed the closed group");
    let refuse = |args: &[&str], input: &[u8]| {
        let out = home.run("json", args, input);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "legacy_read_only", "{args:?}: {error}");
        assert!(files(&old) == *before, "{args:?} changed the closed group");
    };
    for writer in WRITERS {
        let (verb, rest) = writer.split_at(2);
        let target = ["--group", "old", "--as", "demo-capt"];
        refuse(&[verb, &target, rest].concat(), b"");
    }
    let join = ["mail", "join", "late", "--group", "old"];
    let out = home.run("json", &join, b"");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(files(&old) == *before, "a join changed the closed group");
}
