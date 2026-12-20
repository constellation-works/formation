//! Shared admiral integration fixtures.
#![allow(
    dead_code,
    reason = "each integration binary uses a subset of the fixtures"
)]

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub(crate) const DROP_CARD_SCHEMA: &str = "
    DROP TABLE group_history;
    DROP TABLE group_record;
    DROP TABLE procedure_handoff;
    DROP TABLE procedure_attempt;
    DROP TABLE procedure_phase_run;
    DROP TABLE seat_incarnation;
    DROP TABLE procedure_binding;
    DROP TABLE procedure_step;
    DROP TABLE procedure_step_def;
    DROP TABLE procedure_catalog;
    DROP TABLE roster_seat_workspace;
    ALTER TABLE room_request DROP COLUMN binds;
    DROP TABLE seat_card_line;
    DROP TABLE seat_card;
    DROP TABLE roster_workspace;
    DROP TABLE roster_route;
    ALTER TABLE roster_application DROP COLUMN house_rules;
    ALTER TABLE roster_application DROP COLUMN skill;
    ALTER TABLE roster_application DROP COLUMN version;
    ALTER TABLE roster_seat DROP COLUMN crew;
";

pub(crate) const CHIEF: &str = "chief-session";

pub(crate) const CAPTAIN: &str = "captain-session";

pub(crate) const OPEN_REQUEST: &[&str] = &[
    "open",
    "--class",
    "design",
    "--record",
    "task-ref",
    "--ask",
    "Share the cache?",
    "--option",
    "a: Share",
    "--option",
    "b: Keep separate",
    "--recommend",
    "a",
];

/// One room, `trial`, in a disposable Formation home with a chief and a captain joined.
pub(crate) struct Home(TempRoot);

impl Home {
    pub(crate) fn new() -> Self {
        let home = Self(TempRoot::new("FORMATION").unwrap());
        for (session, seat) in [(CHIEF, "chief"), (CAPTAIN, "captain")] {
            let out = home.piped(Some(session), &["join", seat, "--room", "trial"]);
            assert!(out.status.success(), "{out:?}");
        }
        home
    }

    pub(crate) fn command(&self, session: Option<&str>) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", self.0.path())
            .env_remove("FORMATION_GROUP")
            .env_remove("FORMATION_ROOM")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd
    }

    /// A mail command with no terminal: stdin is closed and stdout and stderr are pipes.
    pub(crate) fn piped(&self, session: Option<&str>, args: &[&str]) -> Output {
        self.command(session)
            .arg("mail")
            .args(args)
            .output()
            .unwrap()
    }

    /// A mail command in room `trial` with its stdout on a terminal, printing JSON.
    pub(crate) fn terminal(&self, session: Option<&str>, args: &[&str]) -> super::OnTerminal {
        let mut cmd = self.command(session);
        cmd.args(["mail", "--room", "trial", "--json"]).args(args);
        super::on_terminal(cmd)
    }

    pub(crate) fn terminal_default(
        &self,
        session: Option<&str>,
        args: &[&str],
    ) -> super::OnTerminal {
        let mut cmd = self.command(session);
        cmd.args(["mail", "--json"]).args(args);
        super::on_terminal(cmd)
    }

    pub(crate) fn terminal_default_with_room_env(
        &self,
        session: Option<&str>,
        room: &str,
        args: &[&str],
    ) -> super::OnTerminal {
        let mut cmd = self.command(session);
        cmd.env("FORMATION_ROOM", room)
            .args(["mail", "--json"])
            .args(args);
        super::on_terminal(cmd)
    }

    /// Any Formation command with its stdout on a terminal.
    pub(crate) fn terminal_cmd(&self, session: Option<&str>, args: &[&str]) -> super::OnTerminal {
        let mut cmd = self.command(session);
        cmd.args(args);
        super::on_terminal(cmd)
    }

    /// Run a request command as a joined session in room `trial`, printing JSON.
    pub(crate) fn request_ok(&self, session: &str, args: &[&str]) -> Value {
        let out = self
            .command(Some(session))
            .args(["request", "--room", "trial", "--json"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    pub(crate) fn ok(&self, session: &str, args: &[&str]) -> Value {
        let mut full = vec!["--room", "trial", "--json"];
        full.extend_from_slice(args);
        let out = self.piped(Some(session), &full);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    pub(crate) fn apply_roster(&self, room: &str) {
        let roster = json!({
            "version": 2,
            "seats": [
                {"name": "chief", "role": "chief", "host": "claude-desktop"},
                {
                    "name": "captain",
                    "role": "captain",
                    "workspace": "site",
                    "host": "codex-desktop",
                    "reports_to": "chief"
                }
            ],
            "routes": []
        });
        self.apply_roster_value(room, &roster);
    }

    /// Apply `roster` to `room` from the chief's session, which keeps room `trial`.
    pub(crate) fn apply_roster_value(&self, room: &str, roster: &Value) {
        let mut child = self
            .command(Some(CHIEF))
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
            .write_all(&serde_json::to_vec(roster).unwrap())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    pub(crate) fn send_to_admiral(&self, session: &str, room: &str, id: &str, body: &str) -> Value {
        let out = self.piped(
            Some(session),
            &[
                "--room", room, "send", "admiral", "--id", id, "--body", body,
            ],
        );
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// Close `room` as the admiral from a terminal.
    pub(crate) fn close_room(&self, room: &str) {
        let out = self.terminal_cmd(None, &["roster", "close", "--room", room]);
        assert!(out.status.success(), "{}", out.stderr);
    }

    pub(crate) fn snapshot(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        fn visit(root: &Path, directory: &Path, entries: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                let relative = path.strip_prefix(root).unwrap().to_path_buf();
                if path.is_dir() {
                    entries.insert(relative, None);
                    visit(root, &path, entries);
                } else {
                    entries.insert(relative, Some(std::fs::read(path).unwrap()));
                }
            }
        }

        let root = self.0.path();
        let mut entries = BTreeMap::new();
        visit(root, root, &mut entries);
        entries
    }

    pub(crate) fn assert_unchanged(&self, before: &BTreeMap<PathBuf, Option<Vec<u8>>>) {
        let after = self.snapshot();
        let changed = before
            .iter()
            .filter_map(|(path, contents)| (after.get(path) != Some(contents)).then_some(path))
            .collect::<Vec<_>>();
        let added = after
            .keys()
            .filter(|path| !before.contains_key(*path))
            .collect::<Vec<_>>();
        assert!(
            changed.is_empty() && added.is_empty(),
            "home files changed: {changed:?}; added: {added:?}"
        );
    }

    pub(crate) fn database(&self) -> std::path::PathBuf {
        self.0.path().join("rooms/trial/inbox.sqlite3")
    }

    pub(crate) fn sql(&self, script: &str) {
        let out = self
            .0
            .command("python3")
            .args([
                "-c",
                "import sqlite3 as s,sys; s.connect(sys.argv[1]).executescript(sys.argv[2])",
            ])
            .arg(self.database())
            .arg(script)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    /// Every audit event, oldest first.
    pub(crate) fn audit(&self) -> Vec<Value> {
        let out = self
            .0
            .command("python3")
            .args([
                "-c",
                "import sqlite3 as s,sys,json; print(json.dumps([json.loads(r[0]) for r in \
                 s.connect(sys.argv[1]).execute('SELECT event FROM audit ORDER BY seq')]))",
            ])
            .arg(self.database())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

pub(crate) fn json_of(out: &super::OnTerminal) -> Value {
    assert!(out.status.success(), "{}", out.stderr);
    serde_json::from_str(&out.stdout).unwrap()
}

pub(crate) fn code(stderr: &[u8]) -> String {
    let error: Value = serde_json::from_slice(stderr).unwrap();
    error["code"].as_str().unwrap().to_owned()
}

pub(crate) fn refused(out: &Output, expected: &str) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(code(&out.stderr), expected, "{out:?}");
}

pub(crate) fn terminal_refused(out: &super::OnTerminal, expected: &str) {
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert_eq!(code(out.stderr.as_bytes()), expected, "{}", out.stderr);
}

/// A refusal on a terminal in the readable form: `error: <message>` alone on stderr.
pub(crate) fn terminal_readable_refused(out: &super::OnTerminal, message: &str) {
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert_eq!(out.stderr, format!("error: {message}\n"));
}

/// The admiral's `mail who` row with no mail: counts and no presence.
pub(crate) fn empty_admiral() -> Value {
    json!({
        "name": "admiral",
        "undelivered": 0,
        "unacknowledged": 0,
        "held": null,
        "seen": null,
    })
}

pub(crate) fn admiral_row(who: &Value) -> Value {
    who["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "admiral")
        .cloned()
        .unwrap()
}
