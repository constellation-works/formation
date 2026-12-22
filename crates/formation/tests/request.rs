//! Request behavior through the shipped CLI, joined sessions and ordinary mail.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "unrecoverable integration fixture errors"
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test runs the built binary; production code may not"
)]

#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use cw_testkit::{Goldens, TempRoot};
use serde_json::{Value, json};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use support::{bare_group, staffed};

const COLONEL: &str = "shift-colonel";

const LIEUTENANT: &str = "app-lieutenant";

const ADVISOR: &str = "shift-advisor";

const WORKER: &str = "app-worker";

const WEB_LIEUTENANT: &str = "web-ltain";

const OPEN: &[&str] = &[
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

/// ESC with CSI, OSC closed by BEL, a lone CR, DEL and U+009B.
const CONTROLS: &str = "a\u{1b}[31mred\u{1b}]0;title\u{7}b\rc\u{7f}d\u{9b}2Je";

/// `CONTROLS` as a person reads it, every control written out.
const CONTROLS_SHOWN: &str = "a\\u{1b}[31mred\\u{1b}]0;title\\u{7}b\\rc\\u{7f}d\\u{9b}2Je";

struct Group(TempRoot);

impl Group {
    fn new(joined: &[&str]) -> Self {
        let group = Self(TempRoot::new("FORMATION").unwrap());
        for seat in joined {
            group.join(seat);
        }
        group
    }

    /// A session is bound to one group, so each group gives `seat` its own.
    fn session(group: &str, seat: &str) -> String {
        format!("session-{seat}-{group}")
    }

    fn home(&self) -> std::path::PathBuf {
        self.0.path().join("formation-home")
    }

    fn command(&self) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", self.home())
            .env_remove("FORMATION_GROUP")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        cmd
    }

    fn read<T>(
        &self,
        group: &str,
        read: impl FnOnce(&formation_store::GroupSnapshot<'_>) -> Result<T, formation_core::Error>,
    ) -> T {
        let store = formation_store::HomeStore::open(&self.home()).unwrap();
        let snapshot = store.read().unwrap();
        let id = formation_store::GroupId::try_new(group).unwrap();
        read(&snapshot.group(&id).unwrap()).unwrap()
    }

    fn clear_roster(&self, group: &str) {
        // An empty applied roster keeps the existing request rows.
        staffed::write(&self.home(), group, |tx| tx.roster().replace_seats(&[]));
    }

    fn request_debug(&self, group: &str, id: &str) -> String {
        self.read(group, |group| {
            Ok(format!("{:#?}", group.requests().get(id)?.unwrap()))
        })
    }

    fn request_count(&self, group: &str) -> usize {
        self.read(group, |group| Ok(group.requests().list()?.len()))
    }

    fn join(&self, seat: &str) {
        self.join_in(seat, "trial");
    }

    fn join_in(&self, seat: &str, group: &str) {
        bare_group::open(&self.home(), group);
        let out = self
            .command()
            .env("CLAUDE_CODE_SESSION_ID", Self::session(group, seat))
            .args(["mail", "join", seat, "--group", group])
            .output()
            .unwrap();
        success(out);
    }

    fn apply_roster(&self) {
        self.apply(&self.default_roster());
    }

    fn apply(&self, roster: &Value) {
        self.apply_in("trial", roster);
    }

    fn apply_in(&self, group: &str, roster: &Value) {
        staffed::apply(&self.home(), group, roster);
    }

    fn default_roster(&self) -> Value {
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

    fn request(&self, seat: Option<&str>, args: &[&str]) -> Output {
        self.request_in("trial", seat, args)
    }

    fn request_in(&self, group: &str, seat: Option<&str>, args: &[&str]) -> Output {
        let mut cmd = self.command();
        cmd.arg("request");
        cmd.args(["--group", group]);
        if let Some(seat) = seat {
            cmd.env("CLAUDE_CODE_SESSION_ID", Self::session(group, seat));
        }
        cmd.args(args).output().unwrap()
    }

    /// Carry `trial`'s open requests into `group` as the general, from a terminal.
    fn carry_as_general(&self, group: &str) -> Value {
        let mut command = self.command();
        command.args([
            "request", "carry", "--group", group, "--from", "trial", "--json",
        ]);
        let out = support::on_terminal(command);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    }

    fn close(&self, group: &str) {
        staffed::close(&self.home(), group, COLONEL);
    }

    fn json(&self, seat: Option<&str>, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        parse(self.request(seat, &args))
    }

    fn text(&self, seat: Option<&str>, args: &[&str]) -> String {
        let out = self.request(seat, args);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn refuse(&self, seat: Option<&str>, args: &[&str], code: &str) -> Value {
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
    fn audit(&self, command: &str) -> Vec<Value> {
        let mut python = self.0.command("python3");
        python
            .args([
                "-c",
                "import sqlite3 as s,sys,json; print(json.dumps([json.loads(r[0]) for r in \
                 s.connect(sys.argv[1]).execute('SELECT event FROM group_audit ORDER BY seq')]))",
            ])
            .arg(self.home().join("formation.sqlite3"));
        let out = support::SpawnedChild::spawn(&mut python).wait_within(Duration::from_secs(30));
        assert!(out.status.success(), "{out:?}");
        let events: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        events
            .into_iter()
            .filter(|event| event["command"] == command)
            .collect()
    }

    fn inbox(&self, seat: &str) -> Vec<Value> {
        let out = self
            .command()
            .args(["mail", "inbox", "--group", "trial", "--as", seat])
            .output()
            .unwrap();
        let mut payload = parse(out);
        payload["messages"].as_array_mut().unwrap().split_off(0)
    }

    fn grant(&self, action: &str, seat: &str, workspace: &str) -> Value {
        self.grant_with_limit(action, seat, workspace, "reversible settings")
    }

    fn grant_with_limit(&self, action: &str, seat: &str, workspace: &str, limit: &str) -> Value {
        parse(
            self.command()
                .args([
                    "grant",
                    action,
                    "--group",
                    "trial",
                    "--as",
                    LIEUTENANT,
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
                ])
                .output()
                .unwrap(),
        )
    }

    fn assert_mail(&self, seat: &str, sender: &str, id: &str) {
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

/// Seed a group with a full chain of command in `HomeStore` with `seats`, joining each
/// non-private seat through the CLI so sessions and active seat bindings are real.
struct PlatoonGroup {
    root: TempRoot,
    home: std::path::PathBuf,
}

impl PlatoonGroup {
    fn new() -> Self {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("formation-home");
        Self { root, home }
    }

    fn seat(
        name: &str,
        role: &str,
        workspace: Option<&str>,
        reports_to: Option<&str>,
    ) -> formation_store::RosterSeat {
        formation_store::RosterSeat {
            name: name.to_owned(),
            role: role.to_owned(),
            workspace: workspace.map(str::to_owned),
            workspaces: Vec::new(),
            reports_to: reports_to.map(str::to_owned),
            model: None,
            effort: None,
            record: None,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = self.root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", &self.home)
            .env_remove("FORMATION_GROUP")
            .env_remove("FORMATION_CLI_VERSION")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        cmd
    }

    fn store(&self) -> formation_store::HomeStore {
        formation_store::HomeStore::open(&self.home).unwrap()
    }

    fn join(&self, group: &str, seat: &str, session: &str) {
        bare_group::open(&self.home, group);
        let mut cmd = self.command();
        cmd.env("CODEX_THREAD_ID", session)
            .args(["mail", "join", seat, "--group", group]);
        let out = support::SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(30));
        success(out);
    }

    fn apply_seats(&self, group: &str, seats: &[formation_store::RosterSeat], applied_by: &str) {
        let gid = formation_store::GroupId::try_new(group).unwrap();
        self.store()
            .write_group(&gid, |tx| {
                tx.roster().apply_seats(seats, 1, Some(applied_by), Some(2))
            })
            .unwrap();
    }

    fn run(&self, session: Option<&str>, group: Option<&str>, args: &[&str]) -> Output {
        let mut cmd = self.command();
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        if let Some(group) = group {
            cmd.args(["--group", group]);
        }
        cmd.args(args);
        support::SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(30))
    }

    fn json(&self, session: Option<&str>, group: Option<&str>, args: &[&str]) -> Value {
        let mut full = args.to_vec();
        full.push("--json");
        parse(self.run(session, group, &full))
    }

    fn refuse(
        &self,
        session: Option<&str>,
        group: Option<&str>,
        args: &[&str],
        code: &str,
    ) -> Value {
        let mut full = args.to_vec();
        full.push("--json");
        let out = self.run(session, group, &full);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{error}");
        error
    }
}

#[test]
fn open_reports_the_parent_and_delivers_through_the_hook() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap();
    assert!(id.starts_with("req-trial-"), "{id}");
    assert_eq!(opened["holder"], COLONEL);
    assert_eq!(opened["workspace"], "app");
    assert_eq!(opened["record"], "task-ref");
    assert_eq!(opened["blocking"], true);

    let mut command = group.command();
    command.args(["hook", "--provider", "claude", "--event", "user-prompt"]);
    let hook = parse(run_with_input(
        &mut command,
        &json!({"session_id": Group::session("trial", COLONEL), "prompt": "Check requests"}),
    ));
    let context = hook["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains(&format!("\nRequest {id}\n")), "{context}");

    let mut args = OPEN.to_vec();
    args[2] = "credentials";
    let opened_text = success(
        group
            .command()
            .args(["request", "--group", "trial", "--as", LIEUTENANT])
            .args(args)
            .output()
            .unwrap(),
    );
    assert!(opened_text.contains("request   req-trial-"));
    assert!(opened_text.contains(&format!("holder    {COLONEL}")));
}

fn seat(name: &str, role: &str, reports_to: Option<&str>) -> Value {
    let mut seat = json!({"name": name, "role": role, "host": "claude-desktop"});
    if role == "lieutenant" {
        seat["workspace"] = json!("app");
    }
    if let Some(parent) = reports_to {
        seat["reports_to"] = json!(parent);
    }
    seat
}

fn roster(seats: &[Value]) -> Value {
    json!({"version": 2, "seats": seats, "routes": []})
}

fn colonel_mail(group: &Group, id: &str) -> usize {
    group
        .inbox(COLONEL)
        .iter()
        .filter(|message| message["body"].as_str().unwrap().contains(id))
        .count()
}

#[test]
fn lieutenant_and_major_requests_are_held_by_the_colonel() {
    let group = Group::new(&[COLONEL, LIEUTENANT, ADVISOR]);
    group.apply(&roster(&[
        seat(COLONEL, "colonel", None),
        seat(LIEUTENANT, "lieutenant", Some(COLONEL)),
        seat(ADVISOR, "major", Some(COLONEL)),
    ]));
    for asker in [LIEUTENANT, ADVISOR] {
        let opened = group.json(Some(asker), OPEN);
        let id = opened["id"].as_str().unwrap();
        assert_eq!(opened["holder"], COLONEL, "{asker}");
        assert_eq!(colonel_mail(&group, id), 1, "{asker}");
        group.assert_mail(COLONEL, asker, id);
        let shown = group.json(None, &["show", id]);
        assert_eq!(shown["holder"], COLONEL);
    }
    let waiting = group.json(None, &["list", "--waiting", COLONEL]);
    assert_eq!(waiting.as_array().unwrap().len(), 2);
}

#[test]
fn subordinates_keep_their_parent_and_a_colonel_request_escalates_to_the_general() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    group.apply_roster();
    let opened = group.json(Some(WORKER), OPEN);
    assert_eq!(opened["holder"], LIEUTENANT);
    group.assert_mail(LIEUTENANT, WORKER, opened["id"].as_str().unwrap());

    let own = group.json(Some(COLONEL), OPEN);
    assert_eq!(own["holder"], "general");
    let waiting = group.json(None, &["list", "--waiting", "general"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1);
}

/// A request's text and notes cannot hold a control character, but a grant's limit is free text
/// that a settlement carries, so it is what reaches the screen. It is one field, so a line
/// break in it is shown as `\n` and cannot start a row of its own.
#[test]
fn request_text_shows_control_characters_as_escapes_and_json_keeps_them() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let limit = format!("{CONTROLS}\nsecond line\tafter a tab");
    group.grant_with_limit("add", COLONEL, "app", &limit);
    let notice = group.inbox(COLONEL);
    let body = notice.last().unwrap()["body"].as_str().unwrap();
    let limit_lines: Vec<&str> = body
        .lines()
        .filter(|line| line.contains("second line"))
        .collect();
    assert_eq!(
        limit_lines,
        [r"Limit: a\u{1b}[31mred\u{1b}]0;title\u{7}b\rc\u{7f}d\u{9b}2Je\nsecond line\tafter a tab"],
        "{body:?}"
    );
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap();
    group.json(Some(COLONEL), &["settle", id, "--option", "a"]);

    let shown = group.text(None, &["show", id]);
    assert!(
        shown.contains(&format!(
            "limit     {CONTROLS_SHOWN}\\nsecond line\\tafter a tab\n"
        )),
        "{shown:?}"
    );
    assert!(!shown.contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}']));
    // Ordinary text is unchanged.
    assert!(
        shown.contains("ask       Which design fits?\n"),
        "{shown:?}"
    );
    assert!(shown.contains("  a  Keep it local\n"), "{shown:?}");

    // A piped row stays one line of tab-separated columns, with the same escapes.
    let rows = group.text(None, &["list"]);
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    assert!(
        rows.trim_end()
            .ends_with(&format!("{CONTROLS_SHOWN}\\nsecond line\\tafter a tab")),
        "{rows:?}"
    );
    assert!(!rows.contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}']));

    // A terminal's table shows the escapes too.
    let mut command = group.command();
    command.args(["request", "--group", "trial", "list"]);
    let table = support::on_terminal_sized(command, 300);
    assert!(table.status.success(), "{}", table.stderr);
    assert!(table.stdout.contains("\\u{1b}"), "{}", table.stdout);
    assert!(
        !table
            .stdout
            .contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}'])
    );

    // JSON output and the stored record keep the characters.
    let record = group.json(None, &["show", id]);
    assert_eq!(record["settlement"]["limit"], limit.as_str());
}

/// U+2028, U+2029 and U+202E are not control characters, so `rule::text` accepts them in an
/// ask and an option body. Human list output must still show them as escapes on one row,
/// piped and on a terminal; JSON keeps the stored text.
#[test]
fn request_list_shows_line_separators_and_bidi_marks_as_escapes() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let ask = "Which\u{2028}design\u{2029}fits\u{202e}?";
    let option = "a: Keep\u{2028}it\u{2029}local\u{202e}";
    let opened = group.json(
        Some(LIEUTENANT),
        &[
            "open",
            "--class",
            "design",
            "--record",
            "task-ref",
            "--ask",
            ask,
            "--option",
            option,
            "--option",
            "b: Share the service",
            "--recommend",
            "a",
            "--blocking",
        ],
    );
    assert_eq!(opened["ask"], ask);
    let shown_ask = r"Which\u{2028}design\u{2029}fits\u{202e}?";
    let shown_option = r"a: Keep\u{2028}it\u{2029}local\u{202e}";

    let rows = group.text(None, &["list"]);
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    assert!(rows.contains(shown_ask), "{rows:?}");
    assert!(rows.contains(shown_option), "{rows:?}");
    assert!(!rows.contains(['\u{2028}', '\u{2029}', '\u{202e}']));

    let mut command = group.command();
    command.args(["request", "--group", "trial", "list"]);
    let table = support::on_terminal_sized(command, 300);
    assert!(table.status.success(), "{}", table.stderr);
    assert!(table.stdout.contains(shown_ask), "{}", table.stdout);
    assert!(table.stdout.contains(shown_option), "{}", table.stdout);
    assert!(
        !table.stdout.contains(['\u{2028}', '\u{2029}', '\u{202e}']),
        "{}",
        table.stdout
    );

    let record = group.json(None, &["show", opened["id"].as_str().unwrap()]);
    assert_eq!(record["ask"], ask);
    assert_eq!(
        record["options"][0]["text"],
        "Keep\u{2028}it\u{2029}local\u{202e}"
    );
}

#[test]
fn advice_pass_and_settlement_track_authority_and_send_mail() {
    let group = Group::new(&[COLONEL, LIEUTENANT, ADVISOR, WORKER]);
    group.apply_roster();

    let first = group.json(Some(LIEUTENANT), OPEN);
    let second = group.json(Some(LIEUTENANT), OPEN);
    let third = group.json(Some(WORKER), OPEN);
    let first_id = first["id"].as_str().unwrap();
    let second_id = second["id"].as_str().unwrap();
    let third_id = third["id"].as_str().unwrap();

    group.grant("add", ADVISOR, "app");
    let denied = group.refuse(
        Some(COLONEL),
        &["settle", first_id, "--option", "a"],
        "not_authorized",
    );
    assert!(denied["error"].as_str().unwrap().contains(ADVISOR));
    assert_eq!(group.json(None, &["show", first_id]), first);
    assert!(
        group
            .inbox(LIEUTENANT)
            .iter()
            .all(|message| { !message["body"].as_str().unwrap().contains(first_id) })
    );

    let advice = group.json(
        Some(ADVISOR),
        &[
            "advise",
            first_id,
            "--recommend",
            "b",
            "--note",
            "A second view",
        ],
    );
    assert_eq!(advice["advice"][0]["seat"], ADVISOR);
    assert_eq!(advice["advice"][0]["option"], "b");
    assert_eq!(advice["advice"][0]["note"], "A second view");
    let mut without_advice = advice.clone();
    without_advice["advice"] = json!([]);
    assert_eq!(without_advice, first);
    assert_eq!(group.json(None, &["show", first_id]), advice);
    group.assert_mail(COLONEL, ADVISOR, first_id);
    let waiting = group.json(None, &["list", "--waiting", COLONEL]);
    assert_eq!(waiting, json!([second, advice]));

    group.refuse(Some(ADVISOR), &["pass", third_id], "request_not_holder");
    let passed = group.json(Some(LIEUTENANT), &["pass", third_id]);
    assert_eq!(passed["holder"], COLONEL);
    group.assert_mail(COLONEL, LIEUTENANT, third_id);
    let passed = group.json(
        Some(COLONEL),
        &[
            "pass",
            third_id,
            "--recommend",
            "b",
            "--note",
            "Needs a decision",
        ],
    );
    assert_eq!(passed["holder"], "general");
    assert_eq!(passed["advice"][0]["note"], "Needs a decision");

    // A grant write for a workspace no seat is staffed in is refused, so no
    // covering grant exists yet and the settlement still fails.
    let mut rejected_cmd = group.command();
    rejected_cmd.args([
        "grant",
        "add",
        "--group",
        "trial",
        "--as",
        LIEUTENANT,
        "--to",
        COLONEL,
        "--class",
        "design",
        "--workspace",
        "other-workspace",
        "--limit",
        "reversible settings",
        "--source",
        "operator chat",
    ]);
    let rejected =
        support::SpawnedChild::spawn(&mut rejected_cmd).wait_within(Duration::from_secs(30));
    assert_eq!(rejected.status.code(), Some(1));
    let rejected: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(rejected["code"], "unknown_workspace");
    group.refuse(
        Some(COLONEL),
        &["settle", first_id, "--option", "a"],
        "not_authorized",
    );
    let grant = group.grant("add", COLONEL, "app");
    let settlement = group.json(
        Some(COLONEL),
        &[
            "settle",
            first_id,
            "--option",
            "a",
            "--note",
            "Keep the smaller scope",
        ],
    );
    assert_eq!(settlement["state"], "settled");
    assert_eq!(settlement["settlement"]["option"], "a");
    assert_eq!(settlement["settlement"]["seat"], COLONEL);
    assert_eq!(settlement["settlement"]["grant_id"], grant["id"]);
    assert_eq!(settlement["settlement"]["limit"], "reversible settings");
    assert_eq!(settlement["settlement"]["note"], "Keep the smaller scope");
    group.refuse(
        Some(COLONEL),
        &["settle", first_id, "--option", "a"],
        "request_settled",
    );
    group.assert_mail(LIEUTENANT, COLONEL, first_id);
    group.json(Some(COLONEL), &["settle", second_id, "--option", "b"]);

    assert_eq!(
        group.json(None, &["list", "--waiting", "general"]),
        json!([passed])
    );
    let settled_by = group.json(None, &["list", "--settled-by", COLONEL]);
    assert_eq!(settled_by.as_array().unwrap().len(), 2);
    for record in settled_by.as_array().unwrap() {
        assert_eq!(record["settlement"]["grant_id"], grant["id"]);
        assert_eq!(record["settlement"]["limit"], "reversible settings");
    }

    let grant_id = grant["id"].to_string();
    let revoked = group
        .command()
        .args([
            "grant", "revoke", &grant_id, "--group", "trial", "--as", COLONEL,
        ])
        .output()
        .unwrap();
    success(revoked);
    assert_eq!(group.json(None, &["show", first_id]), settlement);

    let since = settlement["settlement"]["at"].as_str().unwrap();
    let since = group.json(None, &["list", "--settled-by", COLONEL, "--since", since]);
    assert_eq!(since, settled_by);
    assert_eq!(
        group.json(None, &["list", "--since", "9999-01-01T00:00:00Z"]),
        json!([])
    );
}

#[test]
fn open_and_settle_checks_the_askers_own_effective_authority() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let mut args = OPEN.to_vec();
    args.extend(["--settle", "a"]);
    group.grant("add", COLONEL, "app");
    group.refuse(Some(LIEUTENANT), &args, "not_authorized");
    assert_eq!(group.json(None, &["list"]), json!([]));

    group.grant("add", LIEUTENANT, "app");
    group.grant("withhold", LIEUTENANT, "app");
    group.refuse(Some(LIEUTENANT), &args, "not_authorized");
    assert_eq!(group.json(None, &["list"]), json!([]));

    let grant = group.grant("add", LIEUTENANT, "app");
    let with_grant = group.json(Some(LIEUTENANT), &args);
    assert_eq!(with_grant["settlement"]["grant_id"], grant["id"]);
    assert_eq!(with_grant["settlement"]["limit"], "reversible settings");

    args[2] = "land";
    args[4] = "land-ref";
    let opened = group.json(Some(LIEUTENANT), &args);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["state"], "settled");
    assert_eq!(opened["holder"], Value::Null);
    assert_eq!(opened["settlement"]["seat"], LIEUTENANT);
    assert_eq!(opened["settlement"]["option"], "a");
    assert_eq!(opened["settlement"]["grant_id"], Value::Null);
    assert!(
        group
            .inbox(COLONEL)
            .iter()
            .all(|message| { !message["body"].as_str().unwrap().contains(id) })
    );
    group.assert_mail(LIEUTENANT, LIEUTENANT, id);
}

#[test]
fn every_request_command_requires_an_applied_roster() {
    let group = Group::new(&[LIEUTENANT]);
    for args in [
        OPEN,
        &["advise", "missing", "--recommend", "a", "--note", "why"],
        &["settle", "missing", "--option", "a"],
        &["pass", "missing"],
        &["list"],
        &["show", "missing"],
    ] {
        group.refuse(Some(LIEUTENANT), args, "no_roster");
    }
    group.refuse(None, &["list"], "no_roster");
}

#[test]
fn general_settlement_and_reopen_require_a_roster_and_leave_requests_unchanged() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();

    let reopened = group.json(Some(LIEUTENANT), OPEN);
    let reopened_id = reopened["id"].as_str().unwrap();
    group.json(
        Some(COLONEL),
        &[
            "settle",
            reopened_id,
            "--option",
            "a",
            "--general",
            "--source",
            "operator chat",
        ],
    );

    let mut unsettled_args = OPEN.to_vec();
    unsettled_args[4] = "unsettled-ref";
    let unsettled = group.json(Some(LIEUTENANT), &unsettled_args);
    let unsettled_id = unsettled["id"].as_str().unwrap();
    let reopened_before = group.request_debug("trial", reopened_id);
    let unsettled_before = group.request_debug("trial", unsettled_id);

    group.clear_roster("trial");
    group.refuse(
        Some(COLONEL),
        &["reopen", reopened_id, "--general"],
        "no_roster",
    );
    group.refuse(
        Some(COLONEL),
        &[
            "settle",
            unsettled_id,
            "--option",
            "b",
            "--general",
            "--source",
            "operator chat",
        ],
        "no_roster",
    );

    assert_eq!(group.request_debug("trial", reopened_id), reopened_before);
    assert_eq!(group.request_debug("trial", unsettled_id), unsettled_before);
}

#[test]
fn carry_requires_a_destination_roster_and_leaves_both_groups_unchanged() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let source = group.json(Some(LIEUTENANT), OPEN);
    let source_id = source["id"].as_str().unwrap();
    let source_before = group.request_debug("trial", source_id);

    bare_group::open(&group.home(), "tomorrow");
    let mut join = group.command();
    join.env(
        "CLAUDE_CODE_SESSION_ID",
        format!("session-{LIEUTENANT}-tomorrow"),
    )
    .args(["mail", "join", LIEUTENANT, "--group", "tomorrow"]);
    success(join.output().unwrap());

    assert_eq!(group.request_count("tomorrow"), 0);

    let mut carry = group.command();
    carry
        .env(
            "CLAUDE_CODE_SESSION_ID",
            format!("session-{LIEUTENANT}-tomorrow"),
        )
        .args([
            "request", "carry", "--group", "tomorrow", "--from", "trial", "--json",
        ]);
    let out = carry.output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty());
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "no_roster", "{error}");

    assert_eq!(group.request_count("tomorrow"), 0);
    assert_eq!(group.request_debug("trial", source_id), source_before);
}

#[test]
fn a_closed_group_refuses_every_request_write_and_still_reads() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let pending = group.json(Some(LIEUTENANT), OPEN);
    let pending_id = pending["id"].as_str().unwrap();
    let settled = group.json(Some(LIEUTENANT), &open_on("settled-ref", &[]));
    let settled_id = settled["id"].as_str().unwrap();
    general_settle(&group, settled_id, "a");

    let listed = group.json(None, &["list"]);
    let shown_pending = group.json(None, &["show", pending_id]);
    let shown_settled = group.json(None, &["show", settled_id]);
    let pending_before = group.request_debug("trial", pending_id);
    let settled_before = group.request_debug("trial", settled_id);
    let mail = || {
        [COLONEL, LIEUTENANT].map(|seat| {
            let unread = group.read("trial", |group| group.messages().unread(seat));
            unread
                .into_iter()
                .map(|message| message.receipt)
                .collect::<Vec<_>>()
        })
    };
    let mail_before = mail();
    group.close("trial");

    // Each write refuses before it stores, settles or mails anything.
    let refusals: Vec<(Option<&str>, Vec<&str>)> = vec![
        (Some(LIEUTENANT), OPEN.to_vec()),
        (
            Some(COLONEL),
            vec!["advise", pending_id, "--recommend", "b", "--note", "why"],
        ),
        // A delegated settlement: the closed-group check runs before any authority check.
        (Some(COLONEL), vec!["settle", pending_id, "--option", "a"]),
        (
            Some(COLONEL),
            vec![
                "settle",
                pending_id,
                "--option",
                "a",
                "--general",
                "--source",
                "operator chat",
            ],
        ),
        (Some(COLONEL), vec!["pass", pending_id]),
        (Some(COLONEL), vec!["reopen", settled_id, "--general"]),
    ];
    for (seat, args) in &refusals {
        group.refuse(*seat, args, "group_state");
    }
    refuse_on_terminal(
        &group,
        &["settle", pending_id, "--option", "a", "--json"],
        "group_state",
    );
    refuse_on_terminal(&group, &["reopen", settled_id, "--json"], "group_state");

    // The readable verbs keep working on the closed group's record, unchanged.
    assert_eq!(group.json(None, &["list"]), listed);
    assert_eq!(group.json(None, &["show", pending_id]), shown_pending);
    assert_eq!(group.json(None, &["show", settled_id]), shown_settled);
    assert_eq!(group.request_debug("trial", pending_id), pending_before);
    assert_eq!(group.request_debug("trial", settled_id), settled_before);
    assert_eq!(mail(), mail_before);
}

#[test]
fn carry_takes_a_closed_groups_open_requests_and_refuses_a_closed_destination() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let pending = group.json(Some(LIEUTENANT), OPEN);
    let pending_id = pending["id"].as_str().unwrap();
    group.close("trial");
    let source_before = group.request_debug("trial", pending_id);

    // A closed source carries its open request into an open destination, and stays unchanged.
    group.join_in(COLONEL, "tomorrow");
    group.apply_in("tomorrow", &group.default_roster());
    let carried = group.carry_as_general("tomorrow");
    assert_eq!(carried.as_array().unwrap().len(), 1, "{carried}");
    assert_eq!(carried[0]["id"], pending_id);
    assert_eq!(group.request_debug("trial", pending_id), source_before);

    // A closed destination refuses the carry, even with an open source, and stores nothing.
    group.join_in(COLONEL, "later");
    group.apply_in("later", &group.default_roster());
    group.close("later");
    let mut carry = group.command();
    carry.args([
        "request", "carry", "--group", "later", "--from", "trial", "--json",
    ]);
    let out = support::on_terminal(carry);
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    let error: Value = serde_json::from_str(&out.stderr).unwrap();
    assert_eq!(error["code"], "group_state", "{error}");
    assert_eq!(group.request_count("later"), 0);
    assert_eq!(group.request_debug("trial", pending_id), source_before);
}

#[test]
fn unauthorized_settlement_names_the_default_general_holder() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap();
    let before = group.json(None, &["show", id]);

    let refusal = group.refuse(
        Some(LIEUTENANT),
        &["settle", id, "--option", "a"],
        "not_authorized",
    );
    assert!(
        refusal["error"]
            .as_str()
            .unwrap()
            .contains("default holder: general"),
        "{refusal}"
    );
    assert_eq!(group.json(None, &["show", id]), before);
}

#[test]
fn a_failed_notification_rolls_back_the_request() {
    let group = Group::new(&[LIEUTENANT]);
    group.apply_roster();
    group.refuse(Some(LIEUTENANT), OPEN, "unknown_recipient");
    assert_eq!(group.json(None, &["list"]), json!([]));

    group.join(COLONEL);
    let opened = group.json(Some(LIEUTENANT), OPEN);
    group.assert_mail(COLONEL, LIEUTENANT, opened["id"].as_str().unwrap());
}

#[test]
fn general_answers_and_overturns_delegated_settlements() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let first = group.json(Some(LIEUTENANT), OPEN);
    let id = first["id"].as_str().unwrap();
    let missing = group.request(
        Some(LIEUTENANT),
        &["settle", id, "--option", "a", "--general"],
    );
    assert_eq!(missing.status.code(), Some(2));
    let answer = group.json(
        Some(LIEUTENANT),
        &[
            "settle",
            id,
            "--option",
            "b",
            "--general",
            "--source",
            "lieutenant chat",
        ],
    );
    assert_eq!(answer["settlement"]["seat"], "general");
    assert_eq!(answer["settlement"]["source"], "lieutenant chat");
    assert_eq!(answer["settlement"]["entered_by"], LIEUTENANT);
    group.refuse(Some(COLONEL), &["reopen", id], "admiral_required");
    let reopened = group.json(Some(COLONEL), &["reopen", id, "--general"]);
    assert_eq!(reopened["holder"], "general");
    assert_eq!(reopened["overturned"][0]["source"], "lieutenant chat");
    let second = group.json(Some(LIEUTENANT), OPEN);
    let id2 = second["id"].as_str().unwrap();
    group.grant("add", COLONEL, "app");
    group.json(Some(COLONEL), &["settle", id2, "--option", "a"]);
    let reopened = group.json(Some(COLONEL), &["reopen", id2, "--general"]);
    assert_eq!(reopened["overturned"][0]["seat"], COLONEL);
    let listed = group.json(None, &["list", "--settled-by", COLONEL]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["overturned"][0]["seat"], COLONEL);
    group.assert_mail(COLONEL, "general", id2);
    group.assert_mail(LIEUTENANT, "general", id2);
    let boundary = reopened["overturned"][0]["at"].as_str().unwrap();
    let at_boundary = group.json(
        None,
        &["list", "--settled-by", COLONEL, "--since", boundary],
    );
    assert_eq!(at_boundary.as_array().unwrap().len(), 1);
    assert_eq!(at_boundary[0]["id"], id2);
    assert_eq!(
        group.json(
            None,
            &["list", "--settled-by", LIEUTENANT, "--since", boundary]
        ),
        json!([])
    );
    assert_eq!(
        group.json(
            None,
            &[
                "list",
                "--settled-by",
                COLONEL,
                "--since",
                "9999-01-01T00:00:00Z"
            ]
        ),
        json!([])
    );
    let settled_again = group.json(
        Some(COLONEL),
        &[
            "settle",
            id2,
            "--option",
            "b",
            "--general",
            "--source",
            "operator chat",
        ],
    );
    let prior = group.json(
        None,
        &["list", "--settled-by", COLONEL, "--since", boundary],
    );
    assert_eq!(prior.as_array().unwrap().len(), 1);
    assert_eq!(prior[0]["id"], id2);
    for seat in [COLONEL, "general"] {
        assert_eq!(
            group.json(
                None,
                &[
                    "list",
                    "--settled-by",
                    seat,
                    "--since",
                    "9999-01-01T00:00:00Z"
                ]
            ),
            json!([])
        );
    }
    let current = settled_again["settlement"]["at"].as_str().unwrap();
    let current_list = group.json(
        None,
        &["list", "--settled-by", "general", "--since", current],
    );
    assert!(
        current_list
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == id2)
    );
    assert_eq!(
        group.json(
            None,
            &["list", "--waiting", "general", "--settled-by", COLONEL]
        ),
        json!([])
    );
}

#[test]
fn list_puts_blocking_requests_first_and_newer_ones_before_older() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let calm: Vec<&str> = OPEN
        .iter()
        .copied()
        .filter(|arg| *arg != "--blocking")
        .collect();
    let open = |args: &[&str]| group.json(Some(LIEUTENANT), args)["id"].clone();
    let blocking_old = open(OPEN);
    let calm_old = open(&calm);
    let blocking_new = open(OPEN);
    let calm_new = open(&calm);

    let listed = group.json(None, &["list"]);
    let ids: Vec<&Value> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|request| &request["id"])
        .collect();
    assert_eq!(ids, [&blocking_new, &blocking_old, &calm_new, &calm_old]);
}

/// An empty list means that nothing waits on a seat, so a name the group does not know refuses.
#[test]
fn list_filters_refuse_a_name_the_group_does_not_know() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let open = group.json(Some(LIEUTENANT), OPEN);
    let list = |filter: &str, name: &str| {
        let mut command = group.command();
        command.args([
            "request", "list", "--group", "trial", "--json", filter, name,
        ]);
        let out = support::output_with_input(&mut command, group.0.path(), b"");
        let text = if out.status.success() {
            &out.stdout
        } else {
            &out.stderr
        };
        (
            out.status.code(),
            serde_json::from_slice::<Value>(text).unwrap(),
        )
    };

    for filter in ["--waiting", "--settled-by"] {
        for unknown in ["admiral", "liuetenant"] {
            let (code, error) = list(filter, unknown);
            assert_eq!(code, Some(1), "{filter} {unknown}: {error}");
            assert_eq!(error["code"], "unknown_seat", "{filter} {unknown}");
        }
        assert_eq!(list(filter, LIEUTENANT), (Some(0), json!([])), "{filter}");
        assert_eq!(list(filter, "general"), (Some(0), json!([])), "{filter}");
    }
    assert_eq!(list("--waiting", COLONEL), (Some(0), json!([open])));

    // A retired seat stays a known name, and so does one that only a request still names.
    staffed::write(&group.home(), "trial", |tx| {
        tx.seats().retire(LIEUTENANT, 1, 1_700_000_000).map(|_| ())
    });
    assert_eq!(list("--waiting", LIEUTENANT), (Some(0), json!([])));
    staffed::write(&group.home(), "trial", |tx| {
        let mut carried = tx.requests().list()?.remove(0);
        carried.id = "old-r1".to_owned();
        carried.asker = "web-capt".to_owned();
        tx.requests().insert(&carried)
    });
    assert_eq!(list("--settled-by", "web-capt"), (Some(0), json!([])));
}

#[test]
fn general_changes_refuse_a_caller_without_a_joined_seat_and_change_nothing() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let open = group.json(Some(LIEUTENANT), OPEN);
    let id = open["id"].as_str().unwrap();
    let settled = group.json(Some(LIEUTENANT), OPEN);
    let settled_id = settled["id"].as_str().unwrap();
    let answer = group.json(
        Some(LIEUTENANT),
        &[
            "settle",
            settled_id,
            "--option",
            "a",
            "--general",
            "--source",
            "lieutenant chat",
        ],
    );
    assert_eq!(answer["settlement"]["entered_by"], LIEUTENANT);
    let before = group.json(None, &["list"]);
    let mail = (group.inbox(COLONEL).len(), group.inbox(LIEUTENANT).len());

    let settle = [
        "settle",
        id,
        "--option",
        "a",
        "--general",
        "--source",
        "chat",
    ];
    let reopen = ["reopen", settled_id, "--general"];
    for args in [&settle[..], &reopen[..]] {
        let mut absent = args.to_vec();
        absent.push("--json");
        let out = group.request(None, &absent);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "seat_required");

        let mut ghost = group.command();
        ghost
            .env("CLAUDE_CODE_SESSION_ID", "session-ghost")
            .args(["request", "--group", "trial"])
            .args(&absent);
        let out = ghost.output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "unauthorized_session");
    }

    assert_eq!(group.json(None, &["list"]), before);
    assert_eq!(group.json(None, &["show", settled_id]), answer);
    assert_eq!(
        mail,
        (group.inbox(COLONEL).len(), group.inbox(LIEUTENANT).len())
    );
}

#[test]
fn carry_preserves_open_history_and_maps_missing_holders() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    group.apply_roster();
    let opened = group.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap();
    group.json(
        Some(LIEUTENANT),
        &["advise", id, "--recommend", "b", "--note", "context"],
    );
    let closed = group.json(Some(LIEUTENANT), OPEN);
    let closed_id = closed["id"].as_str().unwrap();
    group.json(
        Some(LIEUTENANT),
        &[
            "settle",
            closed_id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
        ],
    );
    group.join_in(COLONEL, "tomorrow");
    let roster = json!({
        "version": 2,
        "seats": [{"name": COLONEL, "role": "colonel", "host": "claude-desktop"}],
        "routes": []
    });
    group.apply_in("tomorrow", &roster);
    let carry = || {
        parse(
            group
                .command()
                .args([
                    "request", "carry", "--group", "tomorrow", "--from", "trial", "--as", COLONEL,
                    "--json",
                ])
                .output()
                .unwrap(),
        )
    };
    let carried = carry();
    assert_eq!(carried.as_array().unwrap().len(), 1);
    assert_eq!(carried[0]["id"], id);
    assert_eq!(carried[0]["holder"], "general");
    assert_eq!(carried[0]["holder_kind"], "general");
    assert_eq!(carried[0]["advice"][0]["note"], "context");
    assert_eq!(general_mail(&group, "tomorrow", id).len(), 1);
    assert_eq!(carry(), json!([]));
}

fn general_mail(group: &Group, name: &str, id: &str) -> Vec<String> {
    group
        .read(name, |group| group.messages().unread("general"))
        .into_iter()
        .filter(|message| message.body.contains(id))
        .map(|message| message.body)
        .collect()
}

#[test]
fn carry_restores_the_general_inbox_entry_and_settling_clears_only_the_destination() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(COLONEL), OPEN);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["holder"], "general");
    assert_eq!(general_mail(&group, "trial", id).len(), 1);

    group.join_in(COLONEL, "tomorrow");
    let roster = json!({
        "version": 2,
        "seats": [{"name": COLONEL, "role": "colonel", "host": "claude-desktop"}],
        "routes": []
    });
    group.apply_in("tomorrow", &roster);
    let carry = || {
        parse(
            group
                .command()
                .args([
                    "request", "carry", "--group", "tomorrow", "--from", "trial", "--as", COLONEL,
                    "--json",
                ])
                .output()
                .unwrap(),
        )
    };
    assert_eq!(carry()[0]["id"], id);
    assert_eq!(carry(), json!([]));

    let waiting = parse(
        group
            .command()
            .args([
                "request",
                "list",
                "--group",
                "tomorrow",
                "--waiting",
                "general",
                "--json",
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(waiting[0]["id"], id);
    let destination = general_mail(&group, "tomorrow", id);
    assert_eq!(destination.len(), 1, "{destination:?}");
    assert_carried_sender(&group, id);

    success(
        group
            .command()
            .env(
                "CLAUDE_CODE_SESSION_ID",
                Group::session("tomorrow", COLONEL),
            )
            .args([
                "request",
                "settle",
                id,
                "--group",
                "tomorrow",
                "--option",
                "a",
                "--general",
                "--source",
                "chat",
            ])
            .output()
            .unwrap(),
    );
    assert!(general_mail(&group, "tomorrow", id).is_empty());
    assert_eq!(general_mail(&group, "trial", id).len(), 1);
}

/// The carried envelope names the operator's seat, never the roster's colonel who took no part.
fn assert_carried_sender(group: &Group, id: &str) {
    let mail = |args: &[&str]| {
        let mut command = group.command();
        command.args(["mail", "--group", "tomorrow"]).args(args);
        support::on_terminal(command)
    };
    let senders = |args: &[&str]| {
        let out = mail(args);
        assert!(out.status.success(), "{}", out.stderr);
        let doc: Value = serde_json::from_str(&out.stdout).unwrap();
        doc["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["body"].as_str().unwrap().contains(id))
            .map(|message| message["sender"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(senders(&["log", "--json"]), ["general"]);
    assert_eq!(senders(&["inbox", "--json"]), ["general"]);
    let text = mail(&["inbox"]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(
        text.stdout.contains(id) && !text.stdout.contains(COLONEL),
        "{}",
        text.stdout
    );
}

fn run_with_input(command: &mut Command, input: &Value) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), input).unwrap();
    child.wait_with_output().unwrap()
}

fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn parse(out: Output) -> Value {
    serde_json::from_str(&success(out)).unwrap()
}

fn two_workspace_roster() -> Value {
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

fn with_workspace<'a>(workspace: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = OPEN.to_vec();
    args.extend(["--workspace", workspace]);
    args.extend(extra);
    args
}

#[test]
fn open_names_a_roster_workspace_and_a_matching_grant_covers_it() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    // An advisor with no workspace can name one; the default stays `all`.
    let named = group.json(Some(ADVISOR), &with_workspace("web", &[]));
    assert_eq!(named["workspace"], "web");
    assert_eq!(named["holder"], COLONEL);
    let shown = group.json(None, &["show", named["id"].as_str().unwrap()]);
    assert_eq!(shown["workspace"], "web");
    let text = success(group.request(None, &["show", named["id"].as_str().unwrap()]));
    assert!(text.contains("(web)"), "{text}");
    assert_eq!(group.json(Some(ADVISOR), OPEN)["workspace"], "all");

    // The asker's own workspace is the default; an explicit value overrides it.
    assert_eq!(group.json(Some(LIEUTENANT), OPEN)["workspace"], "app");
    assert_eq!(
        group.json(Some(LIEUTENANT), &with_workspace("web", &[]))["workspace"],
        "web"
    );
    assert_eq!(
        group.json(Some(LIEUTENANT), &with_workspace("all", &[]))["workspace"],
        "all"
    );

    // Grants are evaluated against the named workspace, not the asker's own.
    let settle = ["--settle", "a"];
    group.grant("add", ADVISOR, "app");
    group.refuse(
        Some(ADVISOR),
        &with_workspace("web", &settle),
        "not_authorized",
    );
    let covered = group.json(Some(ADVISOR), &with_workspace("app", &settle));
    assert_eq!(covered["workspace"], "app");
    assert_eq!(covered["state"], "settled");
    assert_eq!(covered["settlement"]["seat"], ADVISOR);
}

#[test]
fn a_colonel_grant_for_all_settles_a_request_from_any_workspace() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT]);
    // The colonel sits in a workspace of its own, as a colonel staffed from a home workspace does.
    group.apply(&json!({
        "version": 2,
        "seats": [
            {"name": COLONEL, "role": "colonel", "host": "claude-desktop", "workspace": "hq"},
            {"name": LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "app", "reports_to": COLONEL},
            {"name": WEB_LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "web", "reports_to": COLONEL}
        ],
        "routes": []
    }));
    group.grant("add", COLONEL, "all");

    let opened = group.json(Some(WEB_LIEUTENANT), OPEN);
    assert_eq!(opened["workspace"], "web");
    assert_eq!(opened["holder"], COLONEL);
    let id = opened["id"].as_str().unwrap();

    let settled = group.json(Some(COLONEL), &["settle", id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], COLONEL);
}

/// A lieutenant with `workspace` and `workspaces`, and one with `workspaces` alone.
fn multi_workspace_roster() -> Value {
    json!({
        "version": 3,
        "seats": [
            {"name": COLONEL, "role": "colonel", "host": "claude-desktop"},
            {"name": LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "app", "workspaces": ["docs"], "reports_to": COLONEL},
            {"name": WEB_LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspaces": ["web", "site"], "reports_to": COLONEL},
            {"name": ADVISOR, "role": "major", "host": "claude-desktop",
             "reports_to": COLONEL}
        ],
        "routes": []
    })
}

#[test]
fn open_and_settle_resolve_every_assigned_workspace_of_a_multi_workspace_seat() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&multi_workspace_roster());

    // A secondary and a `workspaces`-only workspace are known; a stranger still is not.
    group.refuse(
        Some(ADVISOR),
        &with_workspace("missing", &[]),
        "unknown_workspace",
    );
    // The default workspace of an asker with only `workspaces` is its first one.
    assert_eq!(group.json(Some(WEB_LIEUTENANT), OPEN)["workspace"], "web");

    let secondary = group.json(Some(ADVISOR), &with_workspace("docs", &[]));
    assert_eq!(secondary["workspace"], "docs");
    let only = group.json(Some(ADVISOR), &with_workspace("site", &[]));
    assert_eq!(only["workspace"], "site");
    let secondary_id = secondary["id"].as_str().unwrap();
    let only_id = only["id"].as_str().unwrap();

    // Settling mails the lieutenant assigned the workspace, whichever field assigns it.
    group.grant("add", COLONEL, "docs");
    group.json(Some(COLONEL), &["settle", secondary_id, "--option", "a"]);
    group.assert_mail(LIEUTENANT, COLONEL, secondary_id);
    group.grant("add", COLONEL, "site");
    group.json(Some(COLONEL), &["settle", only_id, "--option", "a"]);
    group.assert_mail(WEB_LIEUTENANT, COLONEL, only_id);
    assert!(
        group
            .inbox(LIEUTENANT)
            .iter()
            .all(|message| !message["body"].as_str().unwrap().contains(only_id))
    );
}

#[test]
fn open_refuses_an_unknown_workspace_and_changes_nothing() {
    let group = Group::new(&[COLONEL, LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    let before = group.inbox(COLONEL).len();
    for workspace in ["missing", "App", ""] {
        let error = group.refuse(
            Some(ADVISOR),
            &with_workspace(workspace, &[]),
            "unknown_workspace",
        );
        assert!(error["error"].as_str().unwrap().contains("`app`"));
    }
    group.refuse(
        Some(ADVISOR),
        &with_workspace("missing", &["--settle", "a"]),
        "unknown_workspace",
    );
    assert_eq!(group.json(None, &["list"]), json!([]));
    assert_eq!(group.inbox(COLONEL).len(), before);
}

#[test]
fn parentless_pass_is_refused_and_retries_once_a_parent_is_set() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    group.apply(&roster(&[
        seat(COLONEL, "colonel", None),
        seat(LIEUTENANT, "lieutenant", None),
        seat(WORKER, "sergeant", Some(LIEUTENANT)),
    ]));
    let opened = group.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();
    assert_eq!(opened["holder"], LIEUTENANT);
    let before = group.json(None, &["show", &id]);
    assert_eq!(before["advice"], json!([]));
    let mail_before = (group.inbox(LIEUTENANT).len(), group.inbox(COLONEL).len());
    assert_eq!(general_mail(&group, "trial", &id).len(), 0);

    let error = group.refuse(Some(LIEUTENANT), &["pass", &id], "request_parent_required");
    assert!(
        error["error"].as_str().unwrap().contains("reports_to"),
        "{error}"
    );
    group.refuse(
        Some(LIEUTENANT),
        &["pass", &id, "--recommend", "b", "--note", "context"],
        "request_parent_required",
    );
    assert_eq!(group.json(None, &["show", &id]), before);
    assert_eq!(group.json(None, &["list"]), json!([before]));
    assert_eq!(
        (group.inbox(LIEUTENANT).len(), group.inbox(COLONEL).len()),
        mail_before
    );
    assert_eq!(general_mail(&group, "trial", &id).len(), 0);

    group.apply(&roster(&[
        seat(COLONEL, "colonel", None),
        seat(LIEUTENANT, "lieutenant", Some(COLONEL)),
        seat(WORKER, "sergeant", Some(LIEUTENANT)),
    ]));
    let passed = group.json(Some(LIEUTENANT), &["pass", &id]);
    assert_eq!(passed["holder"], COLONEL);
    group.assert_mail(COLONEL, LIEUTENANT, &id);

    let escalated = group.json(Some(COLONEL), &["pass", &id]);
    assert_eq!(escalated["holder"], "general");
    assert_eq!(general_mail(&group, "trial", &id).len(), 1);
    let waiting = group.json(None, &["list", "--waiting", "general"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["id"], id);
}

fn holder_or_refusal(
    env: &PlatoonGroup,
    session: Option<&str>,
    group: Option<&str>,
    args: &[&str],
) -> Result<String, String> {
    let mut full = vec!["request"];
    full.extend_from_slice(args);
    full.push("--json");
    let out = env.run(session, group, &full);
    if out.status.success() {
        let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
        return Ok(payload["holder"].as_str().unwrap().to_owned());
    }
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    Err(error["code"].as_str().unwrap().to_owned())
}

/// One routing row: open as the seat, then pass a request it holds.
fn routing_row(role: &str, parent: Option<&str>) -> String {
    use formation_store::contract::{Request, RequestOption, RequestState};
    use time::OffsetDateTime;

    const GROUP: &str = "g-route";
    const SUBJECT: &str = "subject";

    let env = PlatoonGroup::new();
    let mut seats = Vec::new();
    if role == "colonel" {
        seats.push(PlatoonGroup::seat(SUBJECT, "colonel", None, parent));
        seats.push(PlatoonGroup::seat(
            "captain",
            "captain",
            None,
            Some(SUBJECT),
        ));
        seats.push(PlatoonGroup::seat(
            "lieutenant",
            "lieutenant",
            Some("app"),
            Some("captain"),
        ));
    } else {
        seats.push(PlatoonGroup::seat(
            "colonel",
            "colonel",
            None,
            Some("general"),
        ));
        seats.push(PlatoonGroup::seat(
            "captain",
            "captain",
            None,
            Some("colonel"),
        ));
        seats.push(PlatoonGroup::seat(
            "lieutenant",
            "lieutenant",
            Some("app"),
            Some("captain"),
        ));
        seats.push(PlatoonGroup::seat(
            "sergeant",
            "sergeant",
            Some("app"),
            Some("lieutenant"),
        ));
        if role != "private" {
            let ws = matches!(role, "lieutenant" | "sergeant").then_some("app");
            seats.push(PlatoonGroup::seat(SUBJECT, role, ws, parent));
        }
    }

    for entry in &seats {
        env.join(GROUP, &entry.name, &format!("sess-{}", entry.name));
    }
    let applier = if role == "colonel" {
        SUBJECT
    } else {
        "colonel"
    };
    env.apply_seats(GROUP, &seats, applier);

    let (opened, passed) = if role == "private" {
        let mut open_args = vec!["--as", "private"];
        open_args.extend_from_slice(OPEN);
        let opened = holder_or_refusal(&env, None, Some(GROUP), &open_args);
        let passed =
            holder_or_refusal(&env, None, Some(GROUP), &["--as", "private", "pass", "r-1"]);
        (opened, passed)
    } else {
        let sess = format!("sess-{SUBJECT}");
        let opened = holder_or_refusal(&env, Some(&sess), Some(GROUP), OPEN);

        // Seed an open request held by `subject` (with `subject` as asker so `pass` exercises
        // the seat's own pass routing even for ranks without subordinate askers).
        let now = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
        let gid = formation_store::GroupId::try_new(GROUP).unwrap();
        env.store()
            .write_group(&gid, |tx| {
                tx.requests().insert(&Request {
                    id: "g-route-req-pass".to_owned(),
                    class: "design".to_owned(),
                    record: "pass-ref".to_owned(),
                    workspace: "app".to_owned(),
                    binds: vec!["app".to_owned()],
                    ask: "Which design fits?".to_owned(),
                    options: vec![
                        RequestOption {
                            label: "a".to_owned(),
                            text: "Keep it local".to_owned(),
                        },
                        RequestOption {
                            label: "b".to_owned(),
                            text: "Share the service".to_owned(),
                        },
                    ],
                    recommendation: "a".to_owned(),
                    blocking: true,
                    asker: SUBJECT.to_owned(),
                    state: RequestState::Open {
                        holder: Some(SUBJECT.to_owned()),
                    },
                    advice: Vec::new(),
                    overturned: Vec::new(),
                    opened_at: now,
                    updated_at: now,
                })
            })
            .unwrap();
        let passed = holder_or_refusal(
            &env,
            Some(&sess),
            Some(GROUP),
            &["pass", "g-route-req-pass"],
        );
        (opened, passed)
    };

    let parent = parent.map_or_else(|| "none".to_owned(), |name| format!("`{name}`"));
    let label = |outcome: Result<String, String>| match outcome {
        Ok(holder) => format!("`{holder}`"),
        Err(code) => format!("refused `{code}`"),
    };
    format!(
        "| {role} | {parent} | {} | {} |\n",
        label(opened),
        label(passed)
    )
}

/// The per-role routing table the delegated-authority design embeds.
///
/// `scripts/check-request-routing-docs.py` compares the design's table with
/// this golden; refresh both with `make goldens UPDATE=1` and `--write`.
#[test]
fn request_routing_golden() {
    let mut table = String::from(
        "| Seat | `reports_to` | `request open` holder | `request pass` holder |\n\
         | --- | --- | --- | --- |\n",
    );
    for (role, parent) in [
        ("colonel", None),
        ("colonel", Some("general")),
        ("major", None),
        ("major", Some("colonel")),
        ("captain", None),
        ("captain", Some("colonel")),
        ("lieutenant", None),
        ("lieutenant", Some("captain")),
        ("lieutenant", Some("colonel")),
        ("sergeant", None),
        ("sergeant", Some("lieutenant")),
        ("sergeant", Some("colonel")),
        ("private", Some("sergeant")),
    ] {
        table.push_str(&routing_row(role, parent));
    }
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/request-routing.txt", &table)
        .unwrap();
}

fn piped_request(group: &Group, seat: Option<&str>, format: Option<&str>, args: &[&str]) -> Output {
    let mut cmd = group.command();
    cmd.arg("request");
    if let Some(seat) = seat {
        cmd.env("CLAUDE_CODE_SESSION_ID", Group::session("trial", seat));
    } else {
        cmd.args(["--group", "trial"]);
    }
    cmd.args(args);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    cmd.output().unwrap()
}

fn terminal_request(
    group: &Group,
    seat: Option<&str>,
    format: Option<&str>,
    args: &[&str],
) -> support::OnTerminal {
    let mut cmd = group.command();
    cmd.arg("request");
    if let Some(seat) = seat {
        cmd.env("CLAUDE_CODE_SESSION_ID", Group::session("trial", seat));
    } else {
        cmd.args(["--group", "trial"]);
    }
    cmd.args(args);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    support::on_terminal(cmd)
}

/// Refuse a terminal call with `code`: exit 1, nothing on stdout, the error as JSON on stderr.
fn refuse_on_terminal(group: &Group, args: &[&str], code: &str) {
    let out = terminal_request(group, None, None, args);
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    let error: Value = serde_json::from_str(&out.stderr).unwrap();
    assert_eq!(error["code"], code, "{error}");
}

#[test]
fn piped_format_json_selects_the_json_document_and_refusal() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();
    let expected = group.json(None, &["list"]);

    let out = piped_request(&group, None, Some("json"), &["list"]);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed, expected);
    assert_eq!(listed[0]["id"], id);

    let out = piped_request(
        &group,
        Some(LIEUTENANT),
        Some("json"),
        &["settle", &id, "--option", "a"],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "not_authorized", "{error}");
    assert!(error["error"].as_str().is_some(), "{error}");
}

#[test]
fn explicit_json_overrides_a_human_preference() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    group.json(Some(LIEUTENANT), OPEN);
    let expected = group.json(None, &["list"]);

    let out = piped_request(&group, None, Some("human"), &["list", "--json"]);
    assert!(out.status.success(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed, expected);

    let terminal = terminal_request(&group, None, Some("human"), &["list", "--json"]);
    assert!(terminal.status.success(), "{}", terminal.stderr);
    let listed: Value = serde_json::from_str(&terminal.stdout).unwrap();
    assert_eq!(listed, expected);

    let human = piped_request(&group, None, Some("human"), &["list"]);
    assert!(human.status.success(), "{human:?}");
    assert!(serde_json::from_slice::<Value>(&human.stdout).is_err());
    assert!(String::from_utf8(human.stdout).unwrap().contains('\t'));
}

#[test]
fn automatic_list_stays_a_table_on_a_terminal_and_rows_in_a_pipe() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();

    for format in [None, Some("auto"), Some("pretty"), Some("")] {
        let out = piped_request(&group, None, format, &["list"]);
        assert!(out.status.success(), "{format:?} {out:?}");
        assert!(out.stderr.is_empty(), "{format:?} {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(serde_json::from_str::<Value>(&text).is_err());
        let row = text.lines().next().unwrap();
        assert_eq!(row.split('\t').count(), 11, "{format:?} {row}");
        assert!(row.contains(&id), "{format:?} {row}");

        let terminal = terminal_request(&group, None, format, &["list"]);
        assert!(terminal.status.success(), "{format:?} {}", terminal.stderr);
        assert!(terminal.stdout.contains("ID"), "{format:?}");
        assert!(terminal.stdout.contains(&id), "{format:?}");
        assert!(serde_json::from_str::<Value>(&terminal.stdout).is_err());
    }
}

#[test]
fn open_records_bound_workspaces_defaults_to_askers_and_refuses_unknown() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    // Without `--binds`, the request binds its own target workspace and text output omits `binds`.
    let single = group.json(Some(LIEUTENANT), OPEN);
    let single_id = single["id"].as_str().unwrap();
    assert_eq!(single["workspace"], "app");
    assert_eq!(single["binds"], json!(["app"]));
    let single_text = success(group.request(None, &["show", single_id]));
    assert!(!single_text.contains("binds     "), "{single_text}");
    assert_eq!(
        group.json(None, &["show", single_id])["binds"],
        json!(["app"])
    );

    // Without `--binds` and with `--workspace`, the request binds that target workspace.
    let targeted = group.json(Some(ADVISOR), &with_workspace("web", &[]));
    let targeted_id = targeted["id"].as_str().unwrap();
    assert_eq!(targeted["workspace"], "web");
    assert_eq!(targeted["binds"], json!(["web"]));
    let targeted_text = success(group.request(None, &["show", targeted_id]));
    assert!(!targeted_text.contains("binds     "), "{targeted_text}");

    // Repeatable `--binds` stores each workspace once in order; text and JSON both print them.
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web", "--binds", "app"]);
    let multi = group.json(Some(LIEUTENANT), &multi_args);
    let multi_id = multi["id"].as_str().unwrap();
    assert_eq!(multi["workspace"], "app");
    assert_eq!(multi["binds"], json!(["app", "web"]));
    let multi_text = success(group.request(None, &["show", multi_id]));
    assert!(multi_text.contains("binds     app, web\n"), "{multi_text}");
    assert_eq!(
        group.json(None, &["show", multi_id])["binds"],
        json!(["app", "web"])
    );
    let listed = group.json(None, &["list"]);
    let listed_multi = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == multi_id)
        .unwrap();
    assert_eq!(listed_multi["binds"], json!(["app", "web"]));

    // A single bound workspace different from the request's own workspace still shows in text.
    let mut other_args = OPEN.to_vec();
    other_args.extend(["--binds", "web"]);
    let other = group.json(Some(LIEUTENANT), &other_args);
    let other_id = other["id"].as_str().unwrap();
    assert_eq!(other["workspace"], "app");
    assert_eq!(other["binds"], json!(["web"]));
    let other_text = success(group.request(None, &["show", other_id]));
    assert!(other_text.contains("binds     web\n"), "{other_text}");

    // Unknown bound workspace is refused without storing a request or mailing the colonel.
    let before_count = group.json(None, &["list"]).as_array().unwrap().len();
    let before_mail = group.inbox(COLONEL).len();
    let mut bad_args = OPEN.to_vec();
    bad_args.extend(["--binds", "app", "--binds", "missing"]);
    let error = group.refuse(Some(LIEUTENANT), &bad_args, "unknown_workspace");
    assert!(
        error["error"].as_str().unwrap().contains("`app`"),
        "{error}"
    );
    assert_eq!(
        group.json(None, &["list"]).as_array().unwrap().len(),
        before_count
    );
    assert_eq!(group.inbox(COLONEL).len(), before_mail);

    // `request carry` preserves `binds` into the next group.
    group.join_in(COLONEL, "next");
    group.apply_in("next", &two_workspace_roster());
    let carried = parse(group.request_in(
        "next",
        None,
        &["carry", "--from", "trial", "--as", COLONEL, "--json"],
    ));
    let carried_multi = carried
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == multi_id)
        .unwrap();
    assert_eq!(carried_multi["binds"], json!(["app", "web"]));
}

#[test]
fn group_wide_bindings_require_the_general_even_with_a_group_grant() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    group.grant("add", COLONEL, "all");
    group.grant("withhold", COLONEL, "web");

    let mut args = OPEN.to_vec();
    args.extend(["--binds", "app", "--binds", "all"]);
    let opened = group.json(Some(LIEUTENANT), &args);
    let id = opened["id"].as_str().unwrap();
    let before = group.json(None, &["show", id]);
    group.refuse(
        Some(COLONEL),
        &["settle", id, "--option", "a"],
        "room_wide_binding",
    );
    assert_eq!(group.json(None, &["show", id]), before);

    let mut self_settle = args.clone();
    self_settle.extend(["--settle", "a"]);
    group.refuse(Some(LIEUTENANT), &self_settle, "room_wide_binding");

    // A record predating binding lists falls back to its group-wide target.
    let legacy = group.json(Some(ADVISOR), OPEN);
    let legacy_id = legacy["id"].as_str().unwrap();
    // The store never writes `binds` on update, so the pre-binding row is
    // written directly and read back raw.
    let mut python = group.0.command("python3");
    python
        .args([
            "-c",
            "import sqlite3 as s,sys,json; c=s.connect(sys.argv[1]); \
             c.execute(\"UPDATE group_request SET binds='[]' WHERE id=?\",(sys.argv[2],)); \
             c.commit(); print(json.dumps(c.execute(\
             'SELECT workspace, binds FROM group_request WHERE id=?',(sys.argv[2],)).fetchone()))",
        ])
        .arg(group.home().join("formation.sqlite3"))
        .arg(legacy_id);
    let out = support::SpawnedChild::spawn(&mut python).wait_within(Duration::from_secs(30));
    assert!(out.status.success(), "{out:?}");
    let raw: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(raw, json!(["all", "[]"]));
    group.refuse(
        Some(COLONEL),
        &["settle", legacy_id, "--option", "a"],
        "room_wide_binding",
    );
    let settled = group.json(
        Some(COLONEL),
        &[
            "settle",
            legacy_id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "general");
    let settled = group.json(
        Some(COLONEL),
        &[
            "settle",
            id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "general");
}

#[test]
fn settle_requires_covering_grant_in_every_bound_workspace() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    // Lieutenant's catalog default for `land` covers `app` only, not `web`.
    let open_land = [
        "open",
        "--class",
        "land",
        "--record",
        "pr-1",
        "--ask",
        "Land across both?",
        "--option",
        "a: Yes",
        "--option",
        "b: No",
        "--recommend",
        "a",
        "--binds",
        "app",
        "--binds",
        "web",
        "--settle",
        "a",
    ];
    let error = group.refuse(Some(LIEUTENANT), &open_land, "not_authorized");
    assert!(
        error["error"].as_str().unwrap().contains("`web`"),
        "{error}"
    );
    assert_eq!(group.json(None, &["list"]), json!([]));

    // Colonel granted `design` in `app` only cannot settle a request binding `app` and `web`.
    group.grant("add", COLONEL, "app");
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);
    let opened = group.json(Some(LIEUTENANT), &multi_args);
    let id = opened["id"].as_str().unwrap();

    let error = group.refuse(
        Some(COLONEL),
        &["settle", id, "--option", "a"],
        "not_authorized",
    );
    assert!(
        error["error"].as_str().unwrap().contains("`web`"),
        "{error}"
    );
    assert_eq!(group.json(None, &["show", id])["state"], "open");

    // Once covered in `web` too, the colonel settles it and both limits are recorded. A limit is
    // one field: a line break or tab in it cannot start a row of its own.
    group.grant_with_limit("add", COLONEL, "web", "web limit\nsecond line\tend");
    let settled = group.json(Some(COLONEL), &["settle", id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], COLONEL);
    assert_eq!(
        settled["settlement"]["limit"],
        "reversible settings; web limit\nsecond line\tend"
    );
    let workspaces = settled["settlement"]["workspaces"].as_array().unwrap();
    assert_eq!(workspaces.len(), 2, "{settled}");
    assert_eq!(workspaces[0]["workspace"], "app");
    assert_eq!(workspaces[0]["grant_id"], 1);
    assert_eq!(workspaces[0]["limit"], "reversible settings");
    assert_eq!(workspaces[1]["workspace"], "web");
    assert_eq!(workspaces[1]["grant_id"], 2);
    assert_eq!(workspaces[1]["limit"], "web limit\nsecond line\tend");
    assert_eq!(settled["settlement"]["grant_id"], 1);

    let shown = group.text(None, &["show", id]);
    assert!(shown.contains("grant app=1, web=2"), "{shown}");
    assert!(
        shown.contains("authority app: grant 1, limit reversible settings"),
        "{shown}"
    );
    assert!(
        shown.contains("authority web: grant 2, limit web limit\\nsecond line\\tend\n"),
        "{shown}"
    );
}

#[test]
fn settlement_keeps_each_workspace_authority_whatever_order_they_were_bound() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    group.grant_with_limit("add", COLONEL, "app", "app limit");
    group.grant_with_limit("add", COLONEL, "web", "web limit");

    let mut settled = Vec::new();
    for (record, binds) in [
        ("order-ref-1", ["app", "web"]),
        ("order-ref-2", ["web", "app"]),
    ] {
        let mut args = OPEN.to_vec();
        args[4] = record;
        args.extend(["--binds", binds[0], "--binds", binds[1]]);
        let opened = group.json(Some(LIEUTENANT), &args);
        let id = opened["id"].as_str().unwrap();
        let done = group.json(Some(COLONEL), &["settle", id, "--option", "a"]);
        settled.push(done["settlement"].clone());
    }
    assert_eq!(settled[0]["workspaces"], settled[1]["workspaces"]);
    assert_eq!(settled[0]["grant_id"], settled[1]["grant_id"]);
    assert_eq!(settled[0]["limit"], settled[1]["limit"]);
    assert_eq!(
        settled[0]["workspaces"],
        json!([
            {"workspace": "app", "grant_id": 1, "limit": "app limit"},
            {"workspace": "web", "grant_id": 2, "limit": "web limit"},
        ])
    );
}

fn settlement_envelopes(group: &Group, seat: &str, sender: &str, id: &str) -> Vec<Value> {
    group
        .inbox(seat)
        .into_iter()
        .filter(|message| {
            message["sender"] == sender
                && message["request_id"] == id
                && message["body"]
                    .as_str()
                    .is_some_and(|body| body.contains(id) && body.contains("settled"))
        })
        .collect()
}

#[test]
fn settle_two_workspaces_mails_asker_bound_lieutenants_and_colonel_once_each() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);

    // Distinct asker (advisor): asker, both bound lieutenants and the colonel each
    // receive one envelope carrying the request id.
    multi_args[4] = "advisor-ref";
    let from_advisor = group.json(Some(ADVISOR), &multi_args);
    let advisor_id = from_advisor["id"].as_str().unwrap();
    let terminal = terminal_request(
        &group,
        None,
        Some("json"),
        &["settle", advisor_id, "--option", "a"],
    );
    assert!(terminal.status.success(), "{}", terminal.stderr);
    for seat in [ADVISOR, LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, "general", advisor_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }

    // Lieutenant who is also the asker gets one envelope, not two; unbound advisor gets none.
    multi_args[4] = "lieutenant-ref";
    let from_lieutenant = group.json(Some(LIEUTENANT), &multi_args);
    let lieutenant_id = from_lieutenant["id"].as_str().unwrap();
    group.json(
        Some(COLONEL),
        &[
            "settle",
            lieutenant_id,
            "--option",
            "b",
            "--general",
            "--source",
            "colonel chat",
        ],
    );
    for seat in [LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, "general", lieutenant_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, ADVISOR, "general", lieutenant_id).is_empty());

    // Colonel who is also the asker gets one envelope, not two.
    multi_args[4] = "colonel-ref";
    let from_colonel = group.json(Some(COLONEL), &multi_args);
    let colonel_id = from_colonel["id"].as_str().unwrap();
    let terminal = terminal_request(
        &group,
        None,
        Some("json"),
        &["settle", colonel_id, "--option", "a"],
    );
    assert!(terminal.status.success(), "{}", terminal.stderr);
    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        let envelopes = settlement_envelopes(&group, seat, "general", colonel_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, ADVISOR, "general", colonel_id).is_empty());
}

#[test]
fn delegated_settle_mails_bound_workspaces_once_per_seat_and_skips_unjoined() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    group.grant("add", COLONEL, "all");

    // Two workspaces: asker/lieutenant, other bound lieutenant, and their shared colonel
    // each get one envelope from the settling colonel.
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);
    let opened = group.json(Some(LIEUTENANT), &multi_args);
    let id = opened["id"].as_str().unwrap();
    group.json(Some(COLONEL), &["settle", id, "--option", "a"]);

    for seat in [LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, COLONEL, id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, ADVISOR, COLONEL, id).is_empty());

    // A general settlement binding `all` reaches every lieutenant and colonel once each.
    let mut all_args = OPEN.to_vec();
    all_args[4] = "all-ref";
    let all_opened = group.json(Some(ADVISOR), &all_args);
    let all_id = all_opened["id"].as_str().unwrap();
    group.json(
        Some(COLONEL),
        &[
            "settle",
            all_id,
            "--option",
            "b",
            "--general",
            "--source",
            "chat",
        ],
    );
    for seat in [ADVISOR, LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, "general", all_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }

    // An unjoined bound lieutenant on the roster does not fail settlement.
    let partial = Group::new(&[COLONEL, LIEUTENANT]);
    partial.apply(&two_workspace_roster());
    partial.grant("add", COLONEL, "all");
    let partial_opened = partial.json(Some(LIEUTENANT), &multi_args);
    let partial_id = partial_opened["id"].as_str().unwrap();
    let settled = partial.json(Some(COLONEL), &["settle", partial_id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    for seat in [LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&partial, seat, COLONEL, partial_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
}

#[test]
fn settle_one_workspace_mails_asker_lieutenant_and_colonel() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, WORKER]);
    let mut roster = two_workspace_roster();
    roster["seats"].as_array_mut().unwrap().push(json!({
        "name": WORKER, "role": "sergeant", "workspace": "app", "reports_to": LIEUTENANT
    }));
    group.apply(&roster);
    group.grant("add", COLONEL, "app");

    // The asker, its workspace's lieutenant and the colonel each get one envelope; the other
    // workspace's lieutenant gets none.
    let opened = group.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap();
    group.json(Some(LIEUTENANT), &["pass", id]);
    group.json(Some(COLONEL), &["settle", id, "--option", "a"]);

    for seat in [WORKER, LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, COLONEL, id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, WEB_LIEUTENANT, COLONEL, id).is_empty());
}

fn open_on<'a>(record: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = OPEN.to_vec();
    args[4] = record;
    args.extend(extra);
    args
}

fn general_settle(group: &Group, id: &str, option: &str) {
    group.json(
        Some(COLONEL),
        &[
            "settle",
            id,
            "--option",
            option,
            "--general",
            "--source",
            "operator chat",
        ],
    );
}

#[test]
fn open_on_a_record_with_a_standing_ruling_is_refused_and_prints_it() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let ruled = group.json(Some(LIEUTENANT), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    general_settle(&group, ruled_id, "a");
    let inbox = group.inbox(COLONEL).len();
    let before = group.json(None, &["list"]);

    let error = group.refuse(Some(LIEUTENANT), OPEN, "ruling_exists");
    let message = error["error"].as_str().unwrap();
    for shown in [
        ruled_id,
        "Keep it local",
        "settled by `general` with option `a`",
        &format!("--after {ruled_id}"),
    ] {
        assert!(message.contains(shown), "{shown}: {message}");
    }
    // An open that settles at once does not get past the check either.
    group.grant("add", LIEUTENANT, "app");
    group.refuse(
        Some(LIEUTENANT),
        &open_on("task-ref", &["--settle", "a"]),
        "ruling_exists",
    );
    assert_eq!(group.json(None, &["list"]), before);
    assert_eq!(group.inbox(COLONEL).len(), inbox);

    // Only the same record is checked.
    let other = group.json(Some(LIEUTENANT), &open_on("other-ref", &[]));
    assert_eq!(other["state"], "open");

    let events = group.audit("request open");
    let refused = &events[events.len() - 3];
    assert_eq!(refused["status"], "failure");
    assert_eq!(refused["error_code"], "ruling_exists");
    assert_eq!(refused["inputs"]["after"], "absent");
    assert_eq!(refused["inputs"]["record"], "redacted");
}

#[test]
fn after_opens_a_follow_up_only_by_naming_the_newest_standing_ruling() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    // Two requests on one record are open together, so no ruling stands when each opens.
    let first = group.json(Some(LIEUTENANT), OPEN);
    let second = group.json(Some(LIEUTENANT), OPEN);
    let (first_id, second_id) = (
        first["id"].as_str().unwrap(),
        second["id"].as_str().unwrap(),
    );
    // The later settlement is the newest, whatever the order they opened in.
    general_settle(&group, second_id, "b");
    general_settle(&group, first_id, "a");

    for wrong in [second_id, "req-trial-missing"] {
        let error = group.refuse(
            Some(LIEUTENANT),
            &open_on("task-ref", &["--after", wrong]),
            "ruling_exists",
        );
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains(&format!("--after {first_id}")),
            "{message}"
        );
    }
    let count = group.json(None, &["list"]).as_array().unwrap().len();
    assert_eq!(count, 2);

    let follow_up = group.json(
        Some(LIEUTENANT),
        &open_on("task-ref", &["--after", first_id]),
    );
    assert_eq!(follow_up["state"], "open");
    assert_eq!(follow_up["holder"], COLONEL);
    assert_eq!(follow_up["record"], "task-ref");
    assert!(follow_up.get("after").is_none(), "{follow_up}");
    group.assert_mail(COLONEL, LIEUTENANT, follow_up["id"].as_str().unwrap());

    let events = group.audit("request open");
    let succeeded = events.last().unwrap();
    assert_eq!(succeeded["status"], "success");
    assert_eq!(succeeded["inputs"]["after"], json!({"request": first_id}));
    for refused in events.iter().filter(|event| event["status"] == "failure") {
        assert_eq!(refused["inputs"]["after"], "redacted", "{refused}");
        assert!(!refused.to_string().contains("req-trial-missing"));
    }
}

#[test]
fn after_with_settle_follows_the_ruling_and_settles_at_once() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    group.grant("add", LIEUTENANT, "app");
    let ruled = group.json(Some(LIEUTENANT), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    general_settle(&group, ruled_id, "a");

    let settled = group.json(
        Some(LIEUTENANT),
        &open_on("task-ref", &["--settle", "b", "--after", ruled_id]),
    );
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["option"], "b");
}

#[test]
fn a_withdrawn_ruling_does_not_block_and_after_needs_a_standing_one() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let ruled = group.json(Some(LIEUTENANT), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    general_settle(&group, ruled_id, "a");
    group.json(Some(COLONEL), &["reopen", ruled_id, "--general"]);

    // The reopened request holds no ruling, so the record opens as it did before.
    let reopened = group.json(Some(LIEUTENANT), OPEN);
    assert_eq!(reopened["state"], "open");
    // Nothing stands to follow, so `--after` is invalid input, not `ruling_exists`.
    group.refuse(
        Some(LIEUTENANT),
        &open_on("task-ref", &["--after", ruled_id]),
        "invalid_after",
    );
    group.grant("add", LIEUTENANT, "app");
    group.refuse(
        Some(LIEUTENANT),
        &open_on(
            "fresh-ref",
            &["--settle", "a", "--after", "req-trial-missing"],
        ),
        "invalid_after",
    );
    assert_eq!(group.json(None, &["list"]).as_array().unwrap().len(), 2);

    let events = group.audit("request open");
    let refused = events.last().unwrap();
    assert_eq!(refused["error_code"], "invalid_after");
    assert_eq!(refused["inputs"]["after"], "redacted");
    assert!(!refused.to_string().contains("req-trial-missing"));
}

fn request_mail(group: &Group, group_name: &str, seat: &str, id: &str, verb: &str) -> usize {
    group
        .read(group_name, |group| group.messages().unread(seat))
        .iter()
        .filter(|message| message.request_id.as_deref() == Some(id) && message.body.contains(verb))
        .count()
}

#[test]
fn carried_requests_skip_unjoined_asker_and_prior_settler() {
    use formation_store::contract::RequestState;

    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    let mut roster = group.default_roster();
    roster["seats"].as_array_mut().unwrap().push(json!({
        "name": WEB_LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
        "workspace": "web", "reports_to": COLONEL
    }));
    group.apply(&roster);
    let delegated = group.json(
        Some(WORKER),
        &open_on("delegated", &["--binds", "app", "--binds", "web"]),
    );
    let general = group.json(
        Some(WORKER),
        &open_on("general", &["--binds", "app", "--binds", "web"]),
    );
    let delegated_id = delegated["id"].as_str().unwrap();
    let general_id = general["id"].as_str().unwrap();

    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        group.join_in(seat, "tomorrow");
    }
    group.apply_in("tomorrow", &two_workspace_roster());
    parse(group.request_in(
        "tomorrow",
        None,
        &["carry", "--from", "trial", "--as", COLONEL, "--json"],
    ));
    let mut grant = group.command();
    grant.args([
        "grant",
        "add",
        "--group",
        "tomorrow",
        "--as",
        LIEUTENANT,
        "--to",
        COLONEL,
        "--class",
        "design",
        "--workspace",
        "all",
        "--limit",
        "reversible settings",
        "--source",
        "operator chat",
    ]);
    parse(support::SpawnedChild::spawn(&mut grant).wait_within(Duration::from_secs(30)));

    let settled = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &["settle", delegated_id, "--option", "a", "--json"],
    ));
    assert_eq!(settled["state"], "settled");
    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, delegated_id, "settled"),
            1
        );
    }
    assert_eq!(
        request_mail(&group, "tomorrow", WORKER, delegated_id, "settled"),
        0
    );

    let settled = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &[
            "settle",
            general_id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
            "--json",
        ],
    ));
    assert_eq!(settled["state"], "settled");
    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, general_id, "settled"),
            1
        );
    }
    assert_eq!(
        request_mail(&group, "tomorrow", WORKER, general_id, "settled"),
        0
    );

    // Model a historical settlement by a seat absent from this group.
    staffed::write(&group.home(), "tomorrow", |tx| {
        let mut request = tx.requests().get(general_id)?.unwrap();
        if let RequestState::Settled(settlement) = &mut request.state {
            settlement.seat = ADVISOR.to_owned();
        } else {
            panic!("expected settlement");
        }
        tx.requests().update(&request)
    });
    let reopened = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &["reopen", general_id, "--general", "--json"],
    ));
    assert_eq!(reopened["state"], "open");
    for seat in [WORKER, ADVISOR] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, general_id, "reopened"),
            0
        );
    }
    assert_eq!(
        request_mail(&group, "tomorrow", "general", general_id, "reopened"),
        1
    );

    // Joined asker and prior settler still receive their reopen envelopes.
    group.join_in(WORKER, "tomorrow");
    let reopened = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &["reopen", delegated_id, "--general", "--json"],
    ));
    assert_eq!(reopened["state"], "open");
    for seat in [WORKER, COLONEL, "general"] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, delegated_id, "reopened"),
            1
        );
    }
}

#[test]
fn platoon_escalation_chain_advice_and_direct_answers() {
    let env = PlatoonGroup::new();
    let group = "g-23";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("arch-major", "major", None, Some("0-colonel")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        PlatoonGroup::seat("canon-lt", "lieutenant", Some("canon"), Some("0-colonel")),
        PlatoonGroup::seat("canon-sgt", "sergeant", Some("canon"), Some("canon-lt")),
    ];
    for entry in &seats {
        env.join(group, &entry.name, &format!("sess-{}", entry.name));
    }
    env.apply_seats(group, &seats, "0-colonel");

    // 1. Company chain: sergeant -> lieutenant -> captain -> colonel -> general.
    let mut open_company = vec!["request"];
    open_company.extend_from_slice(&open_on("company-chain", &[]));
    let opened = env.json(Some("sess-orbit-sgt"), Some(group), &open_company);
    let company_id = opened["id"].as_str().unwrap().to_owned();
    assert_eq!(opened["holder"], "orbit-lt");

    let passed_capt = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &["request", "pass", &company_id],
    );
    assert_eq!(passed_capt["holder"], "tools-capt");

    // Advice from a major appends a recommendation and preserves the holder.
    let advised_capt = env.json(
        Some("sess-arch-major"),
        Some(group),
        &[
            "request",
            "advise",
            &company_id,
            "--recommend",
            "b",
            "--note",
            "Check shared coupling",
        ],
    );
    assert_eq!(advised_capt["holder"], "tools-capt");
    assert_eq!(advised_capt["advice"].as_array().unwrap().len(), 1);
    assert_eq!(advised_capt["advice"][0]["seat"], "arch-major");

    let passed_col = env.json(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "pass", &company_id],
    );
    assert_eq!(passed_col["holder"], "0-colonel");

    let passed_gen = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &["request", "pass", &company_id],
    );
    assert_eq!(passed_gen["holder"], "general");
    assert_eq!(passed_gen["holder_kind"], "general");

    // Advice while held by general preserves holder and sends no extra mail to general.
    let gen_inbox_before = {
        let mut cmd = env.command();
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["messages"]
            .as_array()
            .unwrap()
            .len()
    };
    let advised_gen = env.json(
        Some("sess-arch-major"),
        Some(group),
        &[
            "request",
            "advise",
            &company_id,
            "--recommend",
            "a",
            "--note",
            "Second pass favors local",
        ],
    );
    assert_eq!(advised_gen["holder"], "general");
    assert_eq!(advised_gen["advice"].as_array().unwrap().len(), 2);
    let gen_inbox_after = {
        let mut cmd = env.command();
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["messages"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(gen_inbox_after, gen_inbox_before);

    // 2. Independent platoon (no captain): sergeant -> lieutenant -> colonel -> general.
    let mut open_indep = vec!["request"];
    open_indep.extend_from_slice(&open_on("indep-chain", &[]));
    let opened_indep = env.json(Some("sess-canon-sgt"), Some(group), &open_indep);
    let indep_id = opened_indep["id"].as_str().unwrap().to_owned();
    assert_eq!(opened_indep["holder"], "canon-lt");
    let passed = env.json(
        Some("sess-canon-lt"),
        Some(group),
        &["request", "pass", &indep_id],
    );
    assert_eq!(passed["holder"], "0-colonel");
    let passed = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &["request", "pass", &indep_id],
    );
    assert_eq!(passed["holder"], "general");

    // 3. Major -> colonel -> general.
    let mut open_major = vec!["request"];
    open_major.extend_from_slice(&open_on("major-chain", &["--binds", "orbit"]));
    let opened_major = env.json(Some("sess-arch-major"), Some(group), &open_major);
    let major_id = opened_major["id"].as_str().unwrap().to_owned();
    assert_eq!(opened_major["holder"], "0-colonel");
    let passed = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &["request", "pass", &major_id],
    );
    assert_eq!(passed["holder"], "general");

    // 4. Direct answers cannot bypass the sole escalation route.
    for seat in ["orbit-sgt", "orbit-lt", "tools-capt", "arch-major"] {
        env.refuse(
            Some(&format!("sess-{seat}")),
            Some(group),
            &[
                "mail",
                "send",
                "general",
                "--id",
                &format!("bypass-{seat}"),
                "--body",
                "Need a direct decision",
            ],
            "general_via_colonel",
        );
    }
    // `admiral` is reserved and not a recipient in a group.
    env.refuse(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "mail",
            "send",
            "admiral",
            "--id",
            "wrong-op",
            "--body",
            "Legacy operator",
        ],
        "reserved_seat",
    );

    // General asks orbit-lt a direct question from a terminal; orbit-lt may answer in place.
    let question_receipt = {
        let mut cmd = env.command();
        cmd.args([
            "mail",
            "send",
            "orbit-lt",
            "--group",
            group,
            "--id",
            "gen-q-1",
            "--body",
            "What is the failing test?",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["receipt"]
            .as_i64()
            .unwrap()
    };
    let q_str = question_receipt.to_string();
    let answer = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &q_str,
            "--id",
            "lt-ans-1",
            "--body",
            "scheduler::retry_backoff",
        ],
    );
    assert!(answer["receipt"].as_i64().is_some());

    // Another seat cannot piggyback on orbit-lt's question receipt.
    env.refuse(
        Some("sess-canon-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &q_str,
            "--id",
            "canon-hijack",
            "--body",
            "Jumping in",
        ],
        "general_via_colonel",
    );

    // Replying to a non-general message or to a request settlement envelope cannot bypass colonel.
    let col_msg = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "mail",
            "send",
            "orbit-lt",
            "--id",
            "col-note-1",
            "--body",
            "Status check",
        ],
    );
    let col_receipt = col_msg["receipt"].as_i64().unwrap().to_string();
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &col_receipt,
            "--id",
            "lt-re-col",
            "--body",
            "Bypassing via colonel receipt",
        ],
        "general_via_colonel",
    );

    // General settles `company_id`, which sends orbit-lt a request-linked envelope from `general`.
    {
        let mut cmd = env.command();
        cmd.args([
            "request",
            "settle",
            &company_id,
            "--option",
            "a",
            "--group",
            group,
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        let settled: Value = serde_json::from_str(&out.stdout).unwrap();
        assert_eq!(settled["settlement"]["seat"], "general");
    }
    let lt_inbox = env.json(Some("sess-orbit-lt"), Some(group), &["mail", "inbox"]);
    let settlement_receipt = lt_inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| {
            message["sender"] == "general"
                && message["body"]
                    .as_str()
                    .is_some_and(|body| body.contains(&company_id))
        })
        .unwrap()["receipt"]
        .as_i64()
        .unwrap()
        .to_string();
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &settlement_receipt,
            "--id",
            "lt-re-req",
            "--body",
            "Bypassing via request receipt",
        ],
        "general_via_colonel",
    );
}

#[test]
fn scoped_settlements_refuse_private_ungranted_captain_former_parent_and_bad_session() {
    let env = PlatoonGroup::new();
    let group = "g-24";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        PlatoonGroup::seat(
            "scribe-lt",
            "lieutenant",
            Some("scribe"),
            Some("tools-capt"),
        ),
    ];
    for entry in &seats {
        env.join(group, &entry.name, &format!("sess-{}", entry.name));
    }
    env.apply_seats(group, &seats, "0-colonel");

    // 1. Catalog defaults: sergeant -> repair, lieutenant -> ship/land, colonel -> staffing.
    let repair = env.json(
        Some("sess-orbit-sgt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "repair",
            "--record",
            "r-repair",
            "--ask",
            "Retry check?",
            "--option",
            "a: Retry",
            "--option",
            "b: Wait",
            "--recommend",
            "a",
            "--settle",
            "a",
        ],
    );
    assert_eq!(repair["state"], "settled");
    assert_eq!(repair["settlement"]["seat"], "orbit-sgt");
    assert_eq!(repair["settlement"]["grant_id"], Value::Null);

    let ship = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "ship",
            "--record",
            "r-ship",
            "--ask",
            "Ship fix?",
            "--option",
            "a: Ship",
            "--option",
            "b: Hold",
            "--recommend",
            "a",
            "--settle",
            "a",
        ],
    );
    assert_eq!(ship["state"], "settled");
    assert_eq!(ship["settlement"]["seat"], "orbit-lt");

    let staffing = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "staffing",
            "--record",
            "r-staff",
            "--binds",
            "orbit",
            "--ask",
            "Add second squad?",
            "--option",
            "a: Add",
            "--option",
            "b: Keep one",
            "--recommend",
            "a",
            "--settle",
            "a",
        ],
    );
    assert_eq!(staffing["state"], "settled");
    assert_eq!(staffing["settlement"]["seat"], "0-colonel");

    // 2. Ungranted captain has no catalog defaults and cannot settle repair/ship/land/design.
    for class in ["repair", "ship", "land", "design"] {
        let req = env.json(
            Some("sess-orbit-lt"),
            Some(group),
            &[
                "request",
                "open",
                "--class",
                class,
                "--record",
                &format!("capt-ungranted-{class}"),
                "--ask",
                "Approve?",
                "--option",
                "a: Yes",
                "--option",
                "b: No",
                "--recommend",
                "a",
            ],
        );
        let id = req["id"].as_str().unwrap();
        assert_eq!(req["holder"], "tools-capt");
        env.refuse(
            Some("sess-tools-capt"),
            Some(group),
            &["request", "settle", id, "--option", "a"],
            "not_authorized",
        );
    }

    // 3. Grant captain `design` on `all` with a limit:
    // settles inside company reach and records the limit.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            group,
            "--to",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "all",
            "--limit",
            "reversible config only",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }
    let req1 = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "capt-granted-1",
            "--ask",
            "Approve config?",
            "--option",
            "a: Yes",
            "--option",
            "b: No",
            "--recommend",
            "a",
        ],
    );
    let req1_id = req1["id"].as_str().unwrap();
    let settled = env.json(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "settle", req1_id, "--option", "a"],
    );
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], "tools-capt");
    assert_eq!(settled["settlement"]["limit"], "reversible config only");

    // 4. Recheck withhold at settlement time.
    let req2 = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "capt-withheld-2",
            "--ask",
            "Approve second?",
            "--option",
            "a: Yes",
            "--option",
            "b: No",
            "--recommend",
            "a",
        ],
    );
    let req2_id = req2["id"].as_str().unwrap().to_owned();
    let withhold_id = {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "withhold",
            "--group",
            group,
            "--to",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["id"]
            .as_i64()
            .unwrap()
            .to_string()
    };
    env.refuse(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "settle", &req2_id, "--option", "a"],
        "not_authorized",
    );
    // Revoke the withhold so only the active grant remains, then move orbit-lt out of tools-capt.
    {
        let mut cmd = env.command();
        cmd.args(["grant", "revoke", &withhold_id, "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }

    // 5. Move orbit-lt to 0-colonel:
    // tools-capt becomes a former parent and loses authority over orbit.
    let moved_seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        PlatoonGroup::seat(
            "scribe-lt",
            "lieutenant",
            Some("scribe"),
            Some("tools-capt"),
        ),
    ];
    env.apply_seats(group, &moved_seats, "0-colonel");

    env.refuse(
        None,
        Some(group),
        &[
            "grant",
            "check",
            "--seat",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
        "not_authorized",
    );
    env.refuse(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "settle", &req2_id, "--option", "a"],
        "not_authorized",
    );
    env.refuse(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "pass", &req2_id],
        "not_authorized",
    );
    // tools-capt still covers scribe, which remains in its company.
    let scribe_req = env.json(
        Some("sess-scribe-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "scribe-ok",
            "--ask",
            "Approve scribe?",
            "--option",
            "a: Yes",
            "--option",
            "b: No",
            "--recommend",
            "a",
        ],
    );
    let scribe_settled = env.json(
        Some("sess-tools-capt"),
        Some(group),
        &[
            "request",
            "settle",
            scribe_req["id"].as_str().unwrap(),
            "--option",
            "a",
        ],
    );
    assert_eq!(scribe_settled["state"], "settled");

    // 6. Refuse private across mail join, grant add, and request open.
    env.refuse(
        Some("sess-private"),
        Some(group),
        &["mail", "join", "private"],
        "private_no_seat",
    );
    env.refuse(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "grant",
            "add",
            "--to",
            "private",
            "--class",
            "repair",
            "--workspace",
            "orbit",
            "--source",
            "chat",
        ],
        "private_no_seat",
    );
    let mut priv_open = vec!["request", "--as", "private"];
    priv_open.extend_from_slice(&open_on("priv-ref", &[]));
    env.refuse(None, Some(group), &priv_open, "private_no_seat");

    // 7. Refuse unauthorized sessions:
    // unbound, cross-group, mismatched `--as`, stale generation, retired.
    let mut open_bad = vec!["request"];
    open_bad.extend_from_slice(&open_on("bad-sess", &[]));
    env.refuse(
        Some("sess-unbound"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    env.join("g-other", "0-colonel", "sess-other-group");
    env.refuse(
        Some("sess-other-group"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    let mut mismatched = vec!["request", "--as", "0-colonel"];
    mismatched.extend_from_slice(&open_on("mismatch-as", &[]));
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &mismatched,
        "unauthorized_session",
    );

    // Rebind orbit-lt to a newer session: the old generation is now refused.
    env.join(group, "orbit-lt", "sess-orbit-lt-gen2");
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    // Retire orbit-sgt: its session is refused.
    let gid = formation_store::GroupId::try_new(group).unwrap();
    env.store()
        .write_group(&gid, |tx| tx.seats().retire("orbit-sgt", 1, 1_700_000_000))
        .unwrap();
    env.refuse(
        Some("sess-orbit-sgt"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    let request_id = repair["id"].as_str().unwrap();
    let reads: &[&[&str]] = &[
        &["grant", "list"],
        &[
            "grant",
            "check",
            "--seat",
            "0-colonel",
            "--class",
            "staffing",
        ],
        &["rule", "list"],
        &["rule", "show", "missing"],
        &["request", "list"],
        &["request", "show", request_id],
    ];
    for session in [
        "sess-unbound",
        "sess-other-group",
        "sess-orbit-lt",
        "sess-orbit-sgt",
    ] {
        for command in reads {
            env.refuse(Some(session), Some(group), command, "unauthorized_session");
        }
        env.refuse(
            Some(session),
            Some(group),
            &["request", "carry", "--from", "g-other"],
            "unauthorized_session",
        );
    }
    for session in [None, Some("sess-0-colonel")] {
        for command in [
            &["grant", "list"][..],
            &[
                "grant",
                "check",
                "--seat",
                "0-colonel",
                "--class",
                "staffing",
            ],
            &["rule", "list"],
            &["request", "list"],
            &["request", "show", request_id],
        ] {
            env.json(session, Some(group), command);
        }
    }
}

#[test]
fn cross_group_carry_requires_named_endpoints_and_recomputes_holders() {
    let env = PlatoonGroup::new();
    let src = "g-src";
    let dst = "g-dst";

    let src_seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
    ];
    for entry in &src_seats {
        env.join(src, &entry.name, &format!("sess-src-{}", entry.name));
    }
    env.apply_seats(src, &src_seats, "0-colonel");

    // Grant tools-capt in g-src so we can prove source grants never carry over.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            src,
            "--to",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "all",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }

    // Open two requests in g-src: one held by tools-capt, one escalated to general.
    let mut open1 = vec!["request"];
    open1.extend_from_slice(&open_on("carry-capt", &[]));
    let req_capt = env.json(Some("sess-src-orbit-lt"), Some(src), &open1);
    let req_capt_id = req_capt["id"].as_str().unwrap().to_owned();
    assert_eq!(req_capt["holder"], "tools-capt");

    let mut open2 = vec!["request"];
    open2.extend_from_slice(&open_on("carry-gen", &[]));
    let req_gen = env.json(Some("sess-src-0-colonel"), Some(src), &open2);
    let req_gen_id = req_gen["id"].as_str().unwrap().to_owned();
    assert_eq!(req_gen["holder"], "general");

    // Destination group drops tools-capt; orbit-lt reports directly to 0-colonel.
    let dst_seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
    ];
    for entry in &dst_seats {
        env.join(dst, &entry.name, &format!("sess-dst-{}", entry.name));
    }
    env.apply_seats(dst, &dst_seats, "0-colonel");

    // Omitting `--group` (relying on session route alone) is refused.
    env.refuse(
        Some("sess-dst-0-colonel"),
        None,
        &["request", "carry", "--from", src],
        "carry_endpoints_required",
    );
    // Identical source and destination is refused.
    env.refuse(
        None,
        Some(src),
        &["request", "carry", "--from", src],
        "invalid_transfer",
    );

    // Terminal general carries with explicit named endpoints.
    let carried: Value = {
        let mut cmd = env.command();
        cmd.args(["request", "carry", "--from", src, "--group", dst, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    };
    let items = carried.as_array().unwrap();
    assert_eq!(items.len(), 2, "{carried}");
    let capt_carried = items.iter().find(|row| row["id"] == req_capt_id).unwrap();
    let gen_carried = items.iter().find(|row| row["id"] == req_gen_id).unwrap();
    assert_eq!(capt_carried["holder"], "0-colonel");
    assert_eq!(gen_carried["holder"], "general");

    // Source grants never leak into destination.
    let dst_grants = env.json(None, Some(dst), &["grant", "list"]);
    assert_eq!(dst_grants["grants"], json!([]));
}

#[test]
fn closed_group_carry_refuses_a_former_colonel_session() {
    use formation_store::contract::{CloseGroup, GroupCloseKind};

    let env = PlatoonGroup::new();
    let src = "g-src-closed";
    let dst = "g-dst-closed";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
    ];
    env.join(src, "0-colonel", "sess-old-colonel");
    env.join(src, "orbit-lt", "sess-src-orbit-lt");
    env.apply_seats(src, &seats, "0-colonel");

    let mut open = vec!["request"];
    open.extend_from_slice(&open_on("closed-carry", &[]));
    let opened = env.json(Some("sess-src-orbit-lt"), Some(src), &open);
    let opened_id = opened["id"].as_str().unwrap().to_owned();

    // Rebind the colonel seat: the old session is displaced before close.
    env.join(src, "0-colonel", "sess-new-colonel");

    // Close the source group; the closing occupant is sess-new-colonel.
    let gid = formation_store::GroupId::try_new(src).unwrap();
    env.store()
        .write(|tx| {
            let revision = tx.groups().get(&gid)?.unwrap().revision;
            tx.groups().close(
                &gid,
                &CloseGroup {
                    expected_revision: revision,
                    kind: GroupCloseKind::Verified,
                    actor: Some("0-colonel"),
                    reason: "done",
                    at: 1_800_000_000,
                    affected_ids: &[],
                    evidence_refs: &[],
                    successors: &[],
                },
            )?;
            Ok(())
        })
        .unwrap();

    env.join(dst, "orbit-lt", "sess-dst-orbit-lt");
    env.join(dst, "0-colonel", "sess-old-colonel");
    env.apply_seats(dst, &seats, "0-colonel");

    // The displaced former colonel session holds destination authority but
    // was not the occupant at close, so the closed source refuses it.
    env.refuse(
        Some("sess-old-colonel"),
        Some(dst),
        &["request", "carry", "--from", src],
        "opening_colonel_required",
    );
    let dst_reqs = env.json(Some("sess-old-colonel"), Some(dst), &["request", "list"]);
    assert_eq!(dst_reqs, json!([]));

    // The closing occupant session carries the open request out.
    env.join(dst, "0-colonel", "sess-new-colonel");
    let carried = env.json(
        Some("sess-new-colonel"),
        Some(dst),
        &["request", "carry", "--from", src],
    );
    let items = carried.as_array().unwrap();
    assert_eq!(items.len(), 1, "{carried}");
    assert_eq!(items[0]["id"], opened_id);
    assert_eq!(items[0]["holder"], "0-colonel");
}

#[test]
fn identical_ids_in_different_groups_cannot_leak_state() {
    use formation_store::contract::{Request, RequestOption, RequestState};
    use time::OffsetDateTime;

    let env = PlatoonGroup::new();
    let alpha = "g-alpha";
    let beta = "g-beta";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
    ];

    for group in [alpha, beta] {
        for entry in &seats {
            env.join(group, &entry.name, &format!("sess-{group}-{}", entry.name));
        }
        env.apply_seats(group, &seats, "0-colonel");
    }

    // Seed identical request ID `shared-req-1` AND identical receipt IDs 1 & 2 in both groups.
    let now = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
    let shared_req = Request {
        id: "shared-req-1".to_owned(),
        class: "design".to_owned(),
        record: "shared-rec".to_owned(),
        workspace: "orbit".to_owned(),
        binds: vec!["orbit".to_owned()],
        ask: "Shared ID question?".to_owned(),
        options: vec![
            RequestOption {
                label: "a".to_owned(),
                text: "Option A".to_owned(),
            },
            RequestOption {
                label: "b".to_owned(),
                text: "Option B".to_owned(),
            },
        ],
        recommendation: "a".to_owned(),
        blocking: true,
        asker: "orbit-lt".to_owned(),
        state: RequestState::Open {
            holder: Some("general".to_owned()),
        },
        advice: Vec::new(),
        overturned: Vec::new(),
        opened_at: now,
        updated_at: now,
    };
    for group in [alpha, beta] {
        let gid = formation_store::GroupId::try_new(group).unwrap();
        env.store()
            .write_group(&gid, |tx| {
                tx.requests().insert(&shared_req)?;
                let r1 = tx.messages().insert(
                    "0-colonel",
                    "general",
                    "req-env-1",
                    "Request shared-req-1 passed",
                    1_700_000_000,
                )?;
                tx.messages().mark_request(r1, "shared-req-1")?;
                assert_eq!(r1, 1);
                let r2 = tx.messages().insert(
                    "general",
                    "orbit-lt",
                    "direct-q-1",
                    "Direct question in this group",
                    1_700_000_001,
                )?;
                assert_eq!(r2, 2);
                Ok(())
            })
            .unwrap();
    }

    // 1. Grant authority isolation: grant 1 in g-alpha does not authorize g-beta.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            alpha,
            "--to",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        assert_eq!(serde_json::from_str::<Value>(&out.stdout).unwrap()["id"], 1);
    }
    let alpha_ok = env.json(
        None,
        Some(alpha),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
    );
    assert_eq!(alpha_ok["grant_id"], 1);
    env.refuse(
        None,
        Some(beta),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
        "not_authorized",
    );

    // Same grant ID `1` in g-beta survives revoking grant `1` in g-alpha.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            beta,
            "--to",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        assert_eq!(serde_json::from_str::<Value>(&out.stdout).unwrap()["id"], 1);
    }
    {
        let mut cmd = env.command();
        cmd.args(["grant", "revoke", "1", "--group", alpha, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }
    env.refuse(
        None,
        Some(alpha),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
        "not_authorized",
    );
    let beta_still_ok = env.json(
        None,
        Some(beta),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
    );
    assert_eq!(beta_still_ok["grant_id"], 1);

    // 2. Request settlement and general-inbox acknowledgment isolation for identical request ID.
    {
        let mut cmd = env.command();
        cmd.args([
            "request",
            "settle",
            "shared-req-1",
            "--option",
            "a",
            "--group",
            alpha,
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }
    let alpha_req = env.json(None, Some(alpha), &["request", "show", "shared-req-1"]);
    let beta_req = env.json(None, Some(beta), &["request", "show", "shared-req-1"]);
    assert_eq!(alpha_req["state"], "settled");
    assert_eq!(beta_req["state"], "open");
    assert_eq!(beta_req["holder"], "general");

    let general_inbox = |group: &str| -> Vec<Value> {
        let mut cmd = env.command();
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["messages"]
            .as_array()
            .unwrap()
            .clone()
    };
    assert!(general_inbox(alpha).is_empty());
    assert_eq!(general_inbox(beta).len(), 1);
    assert_eq!(general_inbox(beta)[0]["receipt"], 1);

    // 3. Receipt acknowledgment and reply isolation for identical receipt ID `2`.
    env.json(
        Some("sess-g-alpha-orbit-lt"),
        Some(alpha),
        &["mail", "ack", "2"],
    );
    env.json(
        Some("sess-g-alpha-orbit-lt"),
        Some(alpha),
        &[
            "mail",
            "send",
            "general",
            "--re",
            "2",
            "--id",
            "alpha-reply",
            "--body",
            "Alpha answer only",
        ],
    );
    let alpha_lt_inbox = env.json(
        Some("sess-g-alpha-orbit-lt"),
        Some(alpha),
        &["mail", "inbox"],
    );
    let beta_lt_inbox = env.json(Some("sess-g-beta-orbit-lt"), Some(beta), &["mail", "inbox"]);
    assert!(
        !alpha_lt_inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["receipt"] == 2)
    );
    assert!(
        beta_lt_inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["receipt"] == 2)
    );
    // Alpha's reply to general appears only in g-alpha's general inbox, never g-beta's.
    assert!(
        general_inbox(alpha)
            .iter()
            .any(|message| message["body"] == "Alpha answer only")
    );
    assert!(
        !general_inbox(beta)
            .iter()
            .any(|message| message["body"] == "Alpha answer only")
    );

    // 4. House rule & retired rule history isolation for identical rule ID `r-shared`.
    let house_v2 = json!({
        "version": 2,
        "subjects": [
            {
                "name": "shipping",
                "covers": "Checks before shipping"
            }
        ],
        "rules": [
            {
                "id": "r-shared",
                "to": ["lieutenant"],
                "about": ["shipping"],
                "rule": "Verify green CI before shipping.",
                "source": "general chat"
            }
        ]
    });
    let empty_house = json!({
        "version": 2,
        "rules": []
    });

    for group in [alpha, beta] {
        let mut cmd = env.command();
        cmd.env("CODEX_THREAD_ID", format!("sess-{group}-0-colonel"))
            .args(["house", "load", "--group", group]);
        success(run_with_input(&mut cmd, &house_v2));
    }
    // Retire `r-shared` in g-alpha only.
    {
        let mut cmd = env.command();
        cmd.env("CODEX_THREAD_ID", "sess-g-alpha-0-colonel")
            .args(["house", "load", "--group", alpha]);
        success(run_with_input(&mut cmd, &empty_house));
    }

    let alpha_active = env.json(None, Some(alpha), &["rule", "list"]);
    let alpha_retired = env.json(None, Some(alpha), &["rule", "list", "--retired"]);
    let beta_active = env.json(None, Some(beta), &["rule", "list"]);
    let beta_retired = env.json(None, Some(beta), &["rule", "list", "--retired"]);
    assert_eq!(alpha_active["rules"].as_array().unwrap().len(), 0);
    assert_eq!(alpha_retired["rules"].as_array().unwrap().len(), 1);
    assert_eq!(alpha_retired["rules"][0]["id"], "r-shared");
    assert_eq!(beta_active["rules"].as_array().unwrap().len(), 1);
    assert_eq!(beta_active["rules"][0]["id"], "r-shared");
    assert_eq!(beta_retired["rules"].as_array().unwrap().len(), 0);
}
