//! Shared request integration fixtures.
#![allow(
    dead_code,
    reason = "each integration binary uses a subset of the fixtures"
)]

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use super::bare_group;
use super::staffed;

pub(crate) const COLONEL: &str = "shift-colonel";

pub(crate) const LIEUTENANT: &str = "app-lieutenant";

pub(crate) const ADVISOR: &str = "shift-advisor";

pub(crate) const WORKER: &str = "app-worker";

pub(crate) const WEB_LIEUTENANT: &str = "web-ltain";

pub(crate) const OPEN: &[&str] = &[
    "open",
    "--class",
    "design",
    "--record",
    "task-ref",
    "--ask",
    "Which design fits?",
    "--option",
    "a: Keep it local",
    "--option",
    "b: Share the service",
    "--recommend",
    "a",
    "--blocking",
];

pub(crate) struct Group(TempRoot);

impl Group {
    pub(crate) fn new(joined: &[&str]) -> Self {
        let group = Self(TempRoot::new("FORMATION").unwrap());
        for seat in joined {
            group.join(seat);
        }
        group
    }

    /// A session is bound to one group, so each group gives `seat` its own.
    pub(crate) fn session(group: &str, seat: &str) -> String {
        format!("session-{seat}-{group}")
    }

    pub(crate) fn home(&self) -> PathBuf {
        self.0.path().join("formation-home")
    }

    pub(crate) fn root_path(&self) -> &Path {
        self.0.path()
    }

    pub(crate) fn tool_command(&self, program: &str) -> Command {
        self.0.command(program)
    }

    pub(crate) fn command(&self) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", self.home())
            .env_remove("FORMATION_GROUP")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        cmd
    }

    pub(crate) fn read<T>(
        &self,
        group: &str,
        read: impl FnOnce(&formation_store::GroupSnapshot<'_>) -> Result<T, formation_core::Error>,
    ) -> T {
        let store = formation_store::HomeStore::open(&self.home()).unwrap();
        let snapshot = store.read().unwrap();
        let id = formation_store::GroupId::try_new(group).unwrap();
        read(&snapshot.group(&id).unwrap()).unwrap()
    }

    pub(crate) fn clear_roster(&self, group: &str) {
        // An empty applied roster keeps the existing request rows.
        staffed::write(&self.home(), group, |tx| tx.roster().replace_seats(&[]));
    }

    pub(crate) fn request_debug(&self, group: &str, id: &str) -> String {
        self.read(group, |group| {
            Ok(format!("{:#?}", group.requests().get(id)?.unwrap()))
        })
    }

    pub(crate) fn request_count(&self, group: &str) -> usize {
        self.read(group, |group| Ok(group.requests().list()?.len()))
    }

    pub(crate) fn join(&self, seat: &str) {
        self.join_in(seat, "trial");
    }

    pub(crate) fn join_in(&self, seat: &str, group: &str) {
        bare_group::open(&self.home(), group);
        let mut cmd = self.command();
        cmd.env("CLAUDE_CODE_SESSION_ID", Self::session(group, seat))
            .args(["mail", "join", seat, "--group", group]);
        success(run(&mut cmd));
    }

    pub(crate) fn apply_roster(&self) {
        self.apply(&self.default_roster());
    }

    pub(crate) fn apply(&self, roster: &Value) {
        self.apply_in("trial", roster);
    }

    pub(crate) fn apply_in(&self, group: &str, roster: &Value) {
        staffed::apply(&self.home(), group, roster);
    }

    pub(crate) fn default_roster(&self) -> Value {
        json!({
            "version": 2,
            "seats": [
                {"name": COLONEL, "role": "colonel", "host": "claude-desktop"},
                {"name": LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
                 "workspace": "app", "reports_to": COLONEL},
                {"name": ADVISOR, "role": "major", "host": "claude-desktop",
                 "reports_to": COLONEL},
                {"name": WORKER, "role": "sergeant", "host": "headless",
                 "workspace": "app", "reports_to": LIEUTENANT}
            ],
            "routes": []
        })
    }

    pub(crate) fn request(&self, seat: Option<&str>, args: &[&str]) -> Output {
        self.request_in("trial", seat, args)
    }

    pub(crate) fn request_in(&self, group: &str, seat: Option<&str>, args: &[&str]) -> Output {
        let mut cmd = self.command();
        cmd.arg("request");
        cmd.args(["--group", group]);
        if let Some(seat) = seat {
            cmd.env("CLAUDE_CODE_SESSION_ID", Self::session(group, seat));
        }
        cmd.args(args);
        run(&mut cmd)
    }

    /// Carry `trial`'s open requests into `group` as the general, from a terminal.
    pub(crate) fn carry_as_general(&self, group: &str) -> Value {
        let mut command = self.command();
        command.args([
            "request", "carry", "--group", group, "--from", "trial", "--json",
        ]);
        let out = super::on_terminal(command);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    }

    pub(crate) fn close(&self, group: &str) {
        staffed::close(&self.home(), group, COLONEL);
    }

    pub(crate) fn json(&self, seat: Option<&str>, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        parse(self.request(seat, &args))
    }

    pub(crate) fn text(&self, seat: Option<&str>, args: &[&str]) -> String {
        let out = self.request(seat, args);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    pub(crate) fn refuse(&self, seat: Option<&str>, args: &[&str], code: &str) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        let out = self.request(seat, &args);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty());
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{error}");
        error
    }

    /// Every audit event of `command`, oldest first.
    pub(crate) fn audit(&self, command: &str) -> Vec<Value> {
        let mut python = self.0.command("python3");
        python
            .args([
                "-c",
                "import sqlite3 as s,sys,json; print(json.dumps([json.loads(r[0]) for r in \
                 s.connect(sys.argv[1]).execute('SELECT event FROM group_audit ORDER BY seq')]))",
            ])
            .arg(self.home().join("formation.sqlite3"));
        let out = run(&mut python);
        assert!(out.status.success(), "{out:?}");
        let events: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        events
            .into_iter()
            .filter(|event| event["command"] == command)
            .collect()
    }

    pub(crate) fn inbox(&self, seat: &str) -> Vec<Value> {
        let mut cmd = self.command();
        cmd.args(["mail", "inbox", "--group", "trial", "--as", seat]);
        let mut payload = parse(run(&mut cmd));
        payload["messages"].as_array_mut().unwrap().split_off(0)
    }

    pub(crate) fn grant(&self, action: &str, seat: &str, workspace: &str) -> Value {
        self.grant_with_limit(action, seat, workspace, "reversible settings")
    }

    pub(crate) fn grant_with_limit(
        &self,
        action: &str,
        seat: &str,
        workspace: &str,
        limit: &str,
    ) -> Value {
        let mut cmd = self.command();
        cmd.args([
            "grant",
            action,
            "--group",
            "trial",
            "--json",
            "--to",
            seat,
            "--class",
            "design",
            "--workspace",
            workspace,
            "--limit",
            limit,
            "--source",
            "operator chat",
        ]);
        super::general::json_of(&super::on_terminal(cmd))
    }

    pub(crate) fn assert_mail(&self, seat: &str, sender: &str, id: &str) {
        let messages: Vec<_> = self
            .inbox(seat)
            .into_iter()
            .filter(|message| {
                message["sender"] == sender && message["body"].as_str().unwrap().contains(id)
            })
            .collect();
        assert_eq!(messages.len(), 1, "{messages:?}");
    }
}

pub(crate) fn seat(name: &str, role: &str, reports_to: Option<&str>) -> Value {
    let mut seat = json!({"name": name, "role": role, "host": "claude-desktop"});
    if role == "lieutenant" {
        seat["workspace"] = json!("app");
    }
    if let Some(parent) = reports_to {
        seat["reports_to"] = json!(parent);
    }
    seat
}

pub(crate) fn roster(seats: &[Value]) -> Value {
    json!({"version": 2, "seats": seats, "routes": []})
}

pub(crate) fn two_workspace_roster() -> Value {
    json!({
        "version": 2,
        "seats": [
            {"name": COLONEL, "role": "colonel", "host": "claude-desktop"},
            {"name": LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "app", "reports_to": COLONEL},
            {"name": WEB_LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "web", "reports_to": COLONEL},
            {"name": ADVISOR, "role": "major", "host": "claude-desktop",
             "reports_to": COLONEL}
        ],
        "routes": []
    })
}

pub(crate) fn open_on<'a>(record: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = OPEN.to_vec();
    args[4] = record;
    args.extend(extra);
    args
}

pub(crate) fn general_mail(group: &Group, name: &str, id: &str) -> Vec<String> {
    group
        .read(name, |group| group.messages().unread("general"))
        .into_iter()
        .filter(|message| message.body.contains(id))
        .map(|message| message.body)
        .collect()
}

pub(crate) fn run(command: &mut Command) -> Output {
    super::SpawnedChild::spawn(command).wait_within(Duration::from_secs(30))
}

pub(crate) fn run_with_input(command: &mut Command, dir: &Path, input: &Value) -> Output {
    let bytes = serde_json::to_vec(input).unwrap();
    super::output_with_input(command, dir, &bytes)
}

pub(crate) fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

pub(crate) fn parse(out: Output) -> Value {
    serde_json::from_str(&success(out)).unwrap()
}
