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

#[path = "support/bare_group.rs"]
mod bare_group;
#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use cw_testkit::{Goldens, TempRoot};
use serde_json::{Value, json};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const CHIEF: &str = "shift-chief";

const CAPTAIN: &str = "app-captain";

const ADVISOR: &str = "shift-advisor";

const WORKER: &str = "app-worker";

const WEB_CAPTAIN: &str = "web-captain";

const UPPER_CHIEF: &str = "upper-chief";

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

struct Room(TempRoot);

impl Room {
    fn new(joined: &[&str]) -> Self {
        let room = Self(TempRoot::new("FORMATION").unwrap());
        for seat in joined {
            room.join(seat);
        }
        room
    }

    fn command(&self) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", self.0.path())
            .env_remove("FORMATION_ROOM")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        cmd
    }

    fn store(&self, room: &str) -> formation_store::Store {
        formation_store::Store::open(&self.0.path().join("rooms").join(room)).unwrap()
    }

    fn clear_roster(&self, room: &str) {
        // Seed an empty applied roster while retaining existing request rows.
        let roster = formation_store::decode(br#"{"version":2,"seats":[],"routes":[]}"#).unwrap();
        self.store(room)
            .write(|tx| tx.roster().replace(&roster))
            .unwrap();
    }

    fn request_debug(&self, room: &str, id: &str) -> String {
        let snapshot = self.store(room).read().unwrap();
        format!("{:#?}", snapshot.requests().get(id).unwrap().unwrap())
    }

    fn join(&self, seat: &str) {
        self.join_in(seat, "trial");
    }

    fn join_in(&self, seat: &str, room: &str) {
        let out = self
            .command()
            .env("CLAUDE_CODE_SESSION_ID", format!("session-{seat}"))
            .args(["mail", "join", seat, "--room", room])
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

    /// Apply `roster` from the chief's session, which keeps every room it has joined.
    fn apply_in(&self, room: &str, roster: &Value) {
        let mut command = self.command();
        command
            .env("CLAUDE_CODE_SESSION_ID", format!("session-{CHIEF}"))
            .args(["roster", "apply", "--room", room]);
        success(run_with_input(&mut command, roster));
    }

    fn default_roster(&self) -> Value {
        json!({
            "version": 2,
            "seats": [
                {"name": CHIEF, "role": "chief", "host": "claude-desktop"},
                {"name": CAPTAIN, "role": "captain", "host": "claude-desktop",
                 "workspace": "app", "reports_to": CHIEF},
                {"name": ADVISOR, "role": "advisor", "host": "claude-desktop",
                 "reports_to": CHIEF},
                {"name": WORKER, "role": "worker", "host": "headless",
                 "workspace": "app", "reports_to": CAPTAIN}
            ],
            "routes": []
        })
    }

    fn request(&self, seat: Option<&str>, args: &[&str]) -> Output {
        self.request_in("trial", seat, args)
    }

    fn request_in(&self, room: &str, seat: Option<&str>, args: &[&str]) -> Output {
        let mut cmd = self.command();
        cmd.arg("request");
        if let Some(seat) = seat {
            cmd.env("CLAUDE_CODE_SESSION_ID", format!("session-{seat}"));
        } else {
            cmd.args(["--room", room]);
        }
        cmd.args(args).output().unwrap()
    }

    /// Carry `trial`'s open requests into `room` as the admiral, from a terminal.
    fn carry_as_admiral(&self, room: &str) -> Value {
        let mut command = self.command();
        command.args([
            "request", "carry", "--room", room, "--from", "trial", "--json",
        ]);
        let out = support::on_terminal(command);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    }

    /// Close `room` from its opening chief's session, as the chief does at the end of a shift.
    fn close_as_chief(&self, room: &str) {
        let mut command = self.command();
        command
            .env("CLAUDE_CODE_SESSION_ID", format!("session-{CHIEF}"))
            .args(["roster", "close", "--room", room, "--json"]);
        success(support::SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(30)));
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
                 s.connect(sys.argv[1]).execute('SELECT event FROM audit ORDER BY seq')]))",
            ])
            .arg(self.0.path().join("rooms/trial/inbox.sqlite3"));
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
            .args(["mail", "inbox", "--room", "trial", "--as", seat])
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
                    "--room",
                    "trial",
                    "--as",
                    CAPTAIN,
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

/// Seed a v2 platoon-command group in `HomeStore` with `seats`, joining each
/// non-private seat via CLI v2 so sessions and active seat bindings are real.
struct V2Group {
    root: TempRoot,
    home: std::path::PathBuf,
}

impl V2Group {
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
            .env_remove("FORMATION_ROOM")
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
        cmd.env("CODEX_THREAD_ID", session).args([
            "--cli-version",
            "2",
            "mail",
            "join",
            seat,
            "--group",
            group,
        ]);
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
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let opened = room.json(Some(CAPTAIN), OPEN);
    let id = opened["id"].as_str().unwrap();
    assert!(id.starts_with("req-trial-"), "{id}");
    assert_eq!(opened["holder"], CHIEF);
    assert_eq!(opened["workspace"], "app");
    assert_eq!(opened["record"], "task-ref");
    assert_eq!(opened["blocking"], true);

    let mut command = room.command();
    command.args(["hook", "--provider", "claude", "--event", "user-prompt"]);
    let hook = parse(run_with_input(
        &mut command,
        &json!({"session_id": format!("session-{CHIEF}"), "prompt": "Check requests"}),
    ));
    let context = hook["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains(&format!("\nRequest {id}\n")), "{context}");

    let mut args = OPEN.to_vec();
    args[2] = "credentials";
    let opened_text = success(
        room.command()
            .args(["request", "--room", "trial", "--as", CAPTAIN])
            .args(args)
            .output()
            .unwrap(),
    );
    assert!(opened_text.contains("request   req-trial-"));
    assert!(opened_text.contains(&format!("holder    {CHIEF}")));
}

fn seat(name: &str, role: &str, reports_to: Option<&str>) -> Value {
    let mut seat = json!({"name": name, "role": role, "host": "claude-desktop"});
    if role == "captain" {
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

fn chief_mail(room: &Room, id: &str) -> usize {
    room.inbox(CHIEF)
        .iter()
        .filter(|message| message["body"].as_str().unwrap().contains(id))
        .count()
}

#[test]
fn captain_advisor_and_aide_requests_are_held_by_the_chief() {
    const AIDE: &str = "shift-aide";
    for explicit in [true, false] {
        let parent = explicit.then_some(CHIEF);
        let room = Room::new(&[CHIEF, CAPTAIN, ADVISOR, AIDE]);
        room.apply(&roster(&[
            seat(CHIEF, "chief", None),
            seat(CAPTAIN, "captain", parent),
            seat(ADVISOR, "advisor", parent),
            seat(AIDE, "aide", parent),
        ]));
        for asker in [CAPTAIN, ADVISOR, AIDE] {
            let opened = room.json(Some(asker), OPEN);
            let id = opened["id"].as_str().unwrap();
            assert_eq!(opened["holder"], CHIEF, "{asker} explicit={explicit}");
            assert_eq!(chief_mail(&room, id), 1, "{asker} explicit={explicit}");
            room.assert_mail(CHIEF, asker, id);
            let shown = room.json(None, &["show", id]);
            assert_eq!(shown["holder"], CHIEF);
        }
        let waiting = room.json(None, &["list", "--waiting", CHIEF]);
        assert_eq!(waiting.as_array().unwrap().len(), 3);
    }
}

#[test]
fn a_chief_request_without_a_unique_chief_is_refused_and_changes_nothing() {
    let cases = [
        (
            "no chief",
            roster(&[seat(CAPTAIN, "captain", None)]),
            "chief_required",
        ),
        (
            "two chiefs",
            roster(&[
                seat(CHIEF, "chief", None),
                seat("second-chief", "chief", None),
                seat(CAPTAIN, "captain", None),
            ]),
            "chief_ambiguous",
        ),
        (
            "parent is a captain",
            roster(&[
                seat(CHIEF, "chief", None),
                seat(CAPTAIN, "captain", Some(CHIEF)),
                seat(ADVISOR, "advisor", Some(CAPTAIN)),
            ]),
            "request_parent_not_chief",
        ),
    ];
    for (label, roster, code) in cases {
        let asker = if label == "parent is a captain" {
            ADVISOR
        } else {
            CAPTAIN
        };
        let room = Room::new(&[CHIEF, CAPTAIN, ADVISOR, "second-chief"]);
        room.apply(&roster);
        let before = (room.inbox(CHIEF), room.inbox("second-chief"));
        let error = room.refuse(Some(asker), OPEN, code);
        assert!(error["error"].as_str().is_some(), "{label}: {error}");
        assert_eq!(room.json(None, &["list"]), json!([]), "{label}");
        assert_eq!(
            before,
            (room.inbox(CHIEF), room.inbox("second-chief")),
            "{label}"
        );
        assert!(room.inbox(CAPTAIN).is_empty(), "{label}");
    }
}

#[test]
fn subordinates_keep_their_parent_and_a_chief_request_escalates_to_the_admiral() {
    let room = Room::new(&[CHIEF, CAPTAIN, WORKER]);
    room.apply_roster();
    let opened = room.json(Some(WORKER), OPEN);
    assert_eq!(opened["holder"], CAPTAIN);
    room.assert_mail(CAPTAIN, WORKER, opened["id"].as_str().unwrap());

    let own = room.json(Some(CHIEF), OPEN);
    assert_eq!(own["holder"], "admiral");
    let waiting = room.json(None, &["list", "--waiting", "admiral"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1);
}

/// A request's text and notes cannot hold a control character, but a grant's limit is free text
/// that a settlement carries, so it is what reaches the screen. It is one field, so a line
/// break in it is shown as `\n` and cannot start a row of its own.
#[test]
fn request_text_shows_control_characters_as_escapes_and_json_keeps_them() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let limit = format!("{CONTROLS}\nsecond line\tafter a tab");
    room.grant_with_limit("add", CHIEF, "app", &limit);
    let notice = room.inbox(CHIEF);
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
    let opened = room.json(Some(CAPTAIN), OPEN);
    let id = opened["id"].as_str().unwrap();
    room.json(Some(CHIEF), &["settle", id, "--option", "a"]);

    let shown = room.text(None, &["show", id]);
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
    let rows = room.text(None, &["list"]);
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    assert!(
        rows.trim_end()
            .ends_with(&format!("{CONTROLS_SHOWN}\\nsecond line\\tafter a tab")),
        "{rows:?}"
    );
    assert!(!rows.contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}']));

    // A terminal's table shows the escapes too.
    let mut command = room.command();
    command.args(["request", "--room", "trial", "list"]);
    let table = support::on_terminal_sized(command, 300);
    assert!(table.status.success(), "{}", table.stderr);
    assert!(table.stdout.contains("\\u{1b}"), "{}", table.stdout);
    assert!(
        !table
            .stdout
            .contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}'])
    );

    // JSON output and the stored record keep the characters.
    let record = room.json(None, &["show", id]);
    assert_eq!(record["settlement"]["limit"], limit.as_str());
}

/// U+2028, U+2029 and U+202E are not control characters, so `rule::text` accepts them in an
/// ask and an option body. Human list output must still show them as escapes on one row,
/// piped and on a terminal; JSON keeps the stored text.
#[test]
fn request_list_shows_line_separators_and_bidi_marks_as_escapes() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let ask = "Which\u{2028}design\u{2029}fits\u{202e}?";
    let option = "a: Keep\u{2028}it\u{2029}local\u{202e}";
    let opened = room.json(
        Some(CAPTAIN),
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

    let rows = room.text(None, &["list"]);
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    assert!(rows.contains(shown_ask), "{rows:?}");
    assert!(rows.contains(shown_option), "{rows:?}");
    assert!(!rows.contains(['\u{2028}', '\u{2029}', '\u{202e}']));

    let mut command = room.command();
    command.args(["request", "--room", "trial", "list"]);
    let table = support::on_terminal_sized(command, 300);
    assert!(table.status.success(), "{}", table.stderr);
    assert!(table.stdout.contains(shown_ask), "{}", table.stdout);
    assert!(table.stdout.contains(shown_option), "{}", table.stdout);
    assert!(
        !table.stdout.contains(['\u{2028}', '\u{2029}', '\u{202e}']),
        "{}",
        table.stdout
    );

    let record = room.json(None, &["show", opened["id"].as_str().unwrap()]);
    assert_eq!(record["ask"], ask);
    assert_eq!(
        record["options"][0]["text"],
        "Keep\u{2028}it\u{2029}local\u{202e}"
    );
}

#[test]
fn advice_pass_and_settlement_track_authority_and_send_mail() {
    let room = Room::new(&[CHIEF, CAPTAIN, ADVISOR, WORKER]);
    room.apply_roster();

    let first = room.json(Some(CAPTAIN), OPEN);
    let second = room.json(Some(CAPTAIN), OPEN);
    let third = room.json(Some(WORKER), OPEN);
    let first_id = first["id"].as_str().unwrap();
    let second_id = second["id"].as_str().unwrap();
    let third_id = third["id"].as_str().unwrap();

    room.grant("add", ADVISOR, "app");
    let denied = room.refuse(
        Some(CHIEF),
        &["settle", first_id, "--option", "a"],
        "not_authorized",
    );
    assert!(denied["error"].as_str().unwrap().contains(ADVISOR));
    assert_eq!(room.json(None, &["show", first_id]), first);
    assert!(
        room.inbox(CAPTAIN)
            .iter()
            .all(|message| { !message["body"].as_str().unwrap().contains(first_id) })
    );

    let advice = room.json(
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
    assert_eq!(room.json(None, &["show", first_id]), advice);
    room.assert_mail(CHIEF, ADVISOR, first_id);
    let waiting = room.json(None, &["list", "--waiting", CHIEF]);
    assert_eq!(waiting, json!([second, advice]));

    room.refuse(Some(ADVISOR), &["pass", third_id], "request_not_holder");
    let passed = room.json(Some(CAPTAIN), &["pass", third_id]);
    assert_eq!(passed["holder"], CHIEF);
    room.assert_mail(CHIEF, CAPTAIN, third_id);
    let passed = room.json(
        Some(CHIEF),
        &[
            "pass",
            third_id,
            "--recommend",
            "b",
            "--note",
            "Needs a decision",
        ],
    );
    assert_eq!(passed["holder"], "admiral");
    assert_eq!(passed["advice"][0]["note"], "Needs a decision");

    // A grant write for a workspace no seat is staffed in is refused, so no
    // covering grant exists yet and the settlement still fails.
    let mut rejected_cmd = room.command();
    rejected_cmd.args([
        "grant",
        "add",
        "--room",
        "trial",
        "--as",
        CAPTAIN,
        "--to",
        CHIEF,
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
    room.refuse(
        Some(CHIEF),
        &["settle", first_id, "--option", "a"],
        "not_authorized",
    );
    let grant = room.grant("add", CHIEF, "app");
    let settlement = room.json(
        Some(CHIEF),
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
    assert_eq!(settlement["settlement"]["seat"], CHIEF);
    assert_eq!(settlement["settlement"]["grant_id"], grant["id"]);
    assert_eq!(settlement["settlement"]["limit"], "reversible settings");
    assert_eq!(settlement["settlement"]["note"], "Keep the smaller scope");
    room.refuse(
        Some(CHIEF),
        &["settle", first_id, "--option", "a"],
        "request_settled",
    );
    room.assert_mail(CAPTAIN, CHIEF, first_id);
    room.json(Some(CHIEF), &["settle", second_id, "--option", "b"]);

    assert_eq!(
        room.json(None, &["list", "--waiting", "admiral"]),
        json!([passed])
    );
    let settled_by = room.json(None, &["list", "--settled-by", CHIEF]);
    assert_eq!(settled_by.as_array().unwrap().len(), 2);
    for record in settled_by.as_array().unwrap() {
        assert_eq!(record["settlement"]["grant_id"], grant["id"]);
        assert_eq!(record["settlement"]["limit"], "reversible settings");
    }

    let grant_id = grant["id"].to_string();
    let revoked = room
        .command()
        .args([
            "grant", "revoke", &grant_id, "--room", "trial", "--as", CHIEF,
        ])
        .output()
        .unwrap();
    success(revoked);
    assert_eq!(room.json(None, &["show", first_id]), settlement);

    let since = settlement["settlement"]["at"].as_str().unwrap();
    let since = room.json(None, &["list", "--settled-by", CHIEF, "--since", since]);
    assert_eq!(since, settled_by);
    assert_eq!(
        room.json(None, &["list", "--since", "9999-01-01T00:00:00Z"]),
        json!([])
    );
}

#[test]
fn open_and_settle_checks_the_askers_own_effective_authority() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let mut args = OPEN.to_vec();
    args.extend(["--settle", "a"]);
    room.grant("add", CHIEF, "app");
    room.refuse(Some(CAPTAIN), &args, "not_authorized");
    assert_eq!(room.json(None, &["list"]), json!([]));

    room.grant("add", CAPTAIN, "app");
    room.grant("withhold", CAPTAIN, "app");
    room.refuse(Some(CAPTAIN), &args, "not_authorized");
    assert_eq!(room.json(None, &["list"]), json!([]));

    let grant = room.grant("add", CAPTAIN, "app");
    let with_grant = room.json(Some(CAPTAIN), &args);
    assert_eq!(with_grant["settlement"]["grant_id"], grant["id"]);
    assert_eq!(with_grant["settlement"]["limit"], "reversible settings");

    args[2] = "land";
    args[4] = "land-ref";
    let opened = room.json(Some(CAPTAIN), &args);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["state"], "settled");
    assert_eq!(opened["holder"], Value::Null);
    assert_eq!(opened["settlement"]["seat"], CAPTAIN);
    assert_eq!(opened["settlement"]["option"], "a");
    assert_eq!(opened["settlement"]["grant_id"], Value::Null);
    assert!(
        room.inbox(CHIEF)
            .iter()
            .all(|message| { !message["body"].as_str().unwrap().contains(id) })
    );
    room.assert_mail(CAPTAIN, CAPTAIN, id);
}

#[test]
fn every_request_command_requires_an_applied_roster() {
    let room = Room::new(&[CAPTAIN]);
    for args in [
        OPEN,
        &["advise", "missing", "--recommend", "a", "--note", "why"],
        &["settle", "missing", "--option", "a"],
        &["pass", "missing"],
        &["list"],
        &["show", "missing"],
    ] {
        room.refuse(Some(CAPTAIN), args, "no_roster");
    }
    room.refuse(None, &["list"], "no_roster");
}

#[test]
fn admiral_settlement_and_reopen_require_a_roster_and_leave_requests_unchanged() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();

    let reopened = room.json(Some(CAPTAIN), OPEN);
    let reopened_id = reopened["id"].as_str().unwrap();
    room.json(
        Some(CHIEF),
        &[
            "settle",
            reopened_id,
            "--option",
            "a",
            "--admiral",
            "--source",
            "operator chat",
        ],
    );

    let mut unsettled_args = OPEN.to_vec();
    unsettled_args[4] = "unsettled-ref";
    let unsettled = room.json(Some(CAPTAIN), &unsettled_args);
    let unsettled_id = unsettled["id"].as_str().unwrap();
    let reopened_before = room.request_debug("trial", reopened_id);
    let unsettled_before = room.request_debug("trial", unsettled_id);

    room.clear_roster("trial");
    room.refuse(
        Some(CHIEF),
        &["reopen", reopened_id, "--admiral"],
        "no_roster",
    );
    room.refuse(
        Some(CHIEF),
        &[
            "settle",
            unsettled_id,
            "--option",
            "b",
            "--admiral",
            "--source",
            "operator chat",
        ],
        "no_roster",
    );

    assert_eq!(room.request_debug("trial", reopened_id), reopened_before);
    assert_eq!(room.request_debug("trial", unsettled_id), unsettled_before);
}

#[test]
fn carry_requires_a_destination_roster_and_leaves_both_rooms_unchanged() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let source = room.json(Some(CAPTAIN), OPEN);
    let source_id = source["id"].as_str().unwrap();
    let source_before = room.request_debug("trial", source_id);

    let mut join = room.command();
    join.env(
        "CLAUDE_CODE_SESSION_ID",
        format!("session-{CAPTAIN}-tomorrow"),
    )
    .args(["mail", "join", CAPTAIN, "--room", "tomorrow"]);
    success(join.output().unwrap());

    let destination = room.store("tomorrow");
    let destination_before = destination.read().unwrap().requests().list().unwrap();
    assert!(destination_before.is_empty());

    let mut carry = room.command();
    carry
        .env(
            "CLAUDE_CODE_SESSION_ID",
            format!("session-{CAPTAIN}-tomorrow"),
        )
        .args([
            "request", "carry", "--room", "tomorrow", "--from", "trial", "--json",
        ]);
    let out = carry.output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty());
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "no_roster", "{error}");

    assert!(
        destination
            .read()
            .unwrap()
            .requests()
            .list()
            .unwrap()
            .is_empty()
    );
    assert_eq!(room.request_debug("trial", source_id), source_before);
}

#[test]
fn a_closed_room_refuses_every_request_write_and_still_reads() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let pending = room.json(Some(CAPTAIN), OPEN);
    let pending_id = pending["id"].as_str().unwrap();
    let settled = room.json(Some(CAPTAIN), &open_on("settled-ref", &[]));
    let settled_id = settled["id"].as_str().unwrap();
    admiral_settle(&room, settled_id, "a");

    let listed = room.json(None, &["list"]);
    let shown_pending = room.json(None, &["show", pending_id]);
    let shown_settled = room.json(None, &["show", settled_id]);
    let pending_before = room.request_debug("trial", pending_id);
    let settled_before = room.request_debug("trial", settled_id);
    let mail_before = (room.inbox(CHIEF), room.inbox(CAPTAIN));
    room.close_as_chief("trial");

    // Each write refuses before it stores, settles or mails anything.
    let refusals: Vec<(Option<&str>, Vec<&str>)> = vec![
        (Some(CAPTAIN), OPEN.to_vec()),
        (
            Some(CHIEF),
            vec!["advise", pending_id, "--recommend", "b", "--note", "why"],
        ),
        // A delegated settlement: the closed-room check runs before any authority check.
        (Some(CHIEF), vec!["settle", pending_id, "--option", "a"]),
        (
            Some(CHIEF),
            vec![
                "settle",
                pending_id,
                "--option",
                "a",
                "--admiral",
                "--source",
                "operator chat",
            ],
        ),
        (Some(CHIEF), vec!["pass", pending_id]),
        (Some(CHIEF), vec!["reopen", settled_id, "--admiral"]),
    ];
    for (seat, args) in &refusals {
        room.refuse(*seat, args, "room_closed");
    }
    refuse_on_terminal(
        &room,
        &["settle", pending_id, "--option", "a", "--json"],
        "room_closed",
    );
    refuse_on_terminal(&room, &["reopen", settled_id, "--json"], "room_closed");

    // The readable verbs keep working on the closed room's record, unchanged.
    assert_eq!(room.json(None, &["list"]), listed);
    assert_eq!(room.json(None, &["show", pending_id]), shown_pending);
    assert_eq!(room.json(None, &["show", settled_id]), shown_settled);
    assert_eq!(room.request_debug("trial", pending_id), pending_before);
    assert_eq!(room.request_debug("trial", settled_id), settled_before);
    assert_eq!((room.inbox(CHIEF), room.inbox(CAPTAIN)), mail_before);
}

#[test]
fn carry_takes_a_closed_rooms_open_requests_and_refuses_a_closed_destination() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let pending = room.json(Some(CAPTAIN), OPEN);
    let pending_id = pending["id"].as_str().unwrap();
    room.close_as_chief("trial");
    let source_before = room.request_debug("trial", pending_id);

    // A closed source carries its open request into an open destination, and stays unchanged.
    room.join_in(CHIEF, "tomorrow");
    room.apply_in("tomorrow", &room.default_roster());
    let carried = room.carry_as_admiral("tomorrow");
    assert_eq!(carried.as_array().unwrap().len(), 1, "{carried}");
    assert_eq!(carried[0]["id"], pending_id);
    assert_eq!(room.request_debug("trial", pending_id), source_before);

    // A closed destination refuses the carry, even with an open source, and stores nothing.
    room.join_in(CHIEF, "later");
    room.apply_in("later", &room.default_roster());
    room.close_as_chief("later");
    let mut carry = room.command();
    carry.args([
        "request", "carry", "--room", "later", "--from", "trial", "--json",
    ]);
    let out = support::on_terminal(carry);
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    let error: Value = serde_json::from_str(&out.stderr).unwrap();
    assert_eq!(error["code"], "room_closed", "{error}");
    assert!(
        room.store("later")
            .read()
            .unwrap()
            .requests()
            .list()
            .unwrap()
            .is_empty()
    );
    assert_eq!(room.request_debug("trial", pending_id), source_before);
}

#[test]
fn unauthorized_settlement_names_the_default_admiral_holder() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let opened = room.json(Some(CAPTAIN), OPEN);
    let id = opened["id"].as_str().unwrap();
    let before = room.json(None, &["show", id]);

    let refusal = room.refuse(
        Some(CAPTAIN),
        &["settle", id, "--option", "a"],
        "not_authorized",
    );
    assert!(
        refusal["error"]
            .as_str()
            .unwrap()
            .contains("default holder: admiral"),
        "{refusal}"
    );
    assert_eq!(room.json(None, &["show", id]), before);
}

#[test]
fn a_failed_notification_rolls_back_the_request() {
    let room = Room::new(&[CAPTAIN]);
    room.apply_roster();
    room.refuse(Some(CAPTAIN), OPEN, "unknown_recipient");
    assert_eq!(room.json(None, &["list"]), json!([]));

    room.join(CHIEF);
    let opened = room.json(Some(CAPTAIN), OPEN);
    room.assert_mail(CHIEF, CAPTAIN, opened["id"].as_str().unwrap());
}

#[test]
fn admiral_answers_and_overturns_delegated_settlements() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let first = room.json(Some(CAPTAIN), OPEN);
    let id = first["id"].as_str().unwrap();
    let missing = room.request(Some(CAPTAIN), &["settle", id, "--option", "a", "--admiral"]);
    assert_eq!(missing.status.code(), Some(2));
    let answer = room.json(
        Some(CAPTAIN),
        &[
            "settle",
            id,
            "--option",
            "b",
            "--admiral",
            "--source",
            "captain chat",
        ],
    );
    assert_eq!(answer["settlement"]["seat"], "admiral");
    assert_eq!(answer["settlement"]["source"], "captain chat");
    assert_eq!(answer["settlement"]["entered_by"], CAPTAIN);
    room.refuse(Some(CHIEF), &["reopen", id], "admiral_required");
    let reopened = room.json(Some(CHIEF), &["reopen", id, "--admiral"]);
    assert_eq!(reopened["holder"], "admiral");
    assert_eq!(reopened["overturned"][0]["source"], "captain chat");
    let second = room.json(Some(CAPTAIN), OPEN);
    let id2 = second["id"].as_str().unwrap();
    room.grant("add", CHIEF, "app");
    room.json(Some(CHIEF), &["settle", id2, "--option", "a"]);
    let reopened = room.json(Some(CHIEF), &["reopen", id2, "--admiral"]);
    assert_eq!(reopened["overturned"][0]["seat"], CHIEF);
    let listed = room.json(None, &["list", "--settled-by", CHIEF]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["overturned"][0]["seat"], CHIEF);
    room.assert_mail(CHIEF, "admiral", id2);
    room.assert_mail(CAPTAIN, "admiral", id2);
    let boundary = reopened["overturned"][0]["at"].as_str().unwrap();
    let at_boundary = room.json(None, &["list", "--settled-by", CHIEF, "--since", boundary]);
    assert_eq!(at_boundary.as_array().unwrap().len(), 1);
    assert_eq!(at_boundary[0]["id"], id2);
    assert_eq!(
        room.json(
            None,
            &["list", "--settled-by", CAPTAIN, "--since", boundary]
        ),
        json!([])
    );
    assert_eq!(
        room.json(
            None,
            &[
                "list",
                "--settled-by",
                CHIEF,
                "--since",
                "9999-01-01T00:00:00Z"
            ]
        ),
        json!([])
    );
    let settled_again = room.json(
        Some(CHIEF),
        &[
            "settle",
            id2,
            "--option",
            "b",
            "--admiral",
            "--source",
            "operator chat",
        ],
    );
    let prior = room.json(None, &["list", "--settled-by", CHIEF, "--since", boundary]);
    assert_eq!(prior.as_array().unwrap().len(), 1);
    assert_eq!(prior[0]["id"], id2);
    for seat in [CHIEF, "admiral"] {
        assert_eq!(
            room.json(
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
    let current_list = room.json(
        None,
        &["list", "--settled-by", "admiral", "--since", current],
    );
    assert!(
        current_list
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == id2)
    );
    assert_eq!(
        room.json(
            None,
            &["list", "--waiting", "admiral", "--settled-by", CHIEF]
        ),
        json!([])
    );
}

#[test]
fn admiral_changes_refuse_a_caller_without_a_joined_seat_and_change_nothing() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let open = room.json(Some(CAPTAIN), OPEN);
    let id = open["id"].as_str().unwrap();
    let settled = room.json(Some(CAPTAIN), OPEN);
    let settled_id = settled["id"].as_str().unwrap();
    let answer = room.json(
        Some(CAPTAIN),
        &[
            "settle",
            settled_id,
            "--option",
            "a",
            "--admiral",
            "--source",
            "captain chat",
        ],
    );
    assert_eq!(answer["settlement"]["entered_by"], CAPTAIN);
    let before = room.json(None, &["list"]);
    let mail = (room.inbox(CHIEF).len(), room.inbox(CAPTAIN).len());

    let settle = [
        "settle",
        id,
        "--option",
        "a",
        "--admiral",
        "--source",
        "chat",
    ];
    let reopen = ["reopen", settled_id, "--admiral"];
    for args in [&settle[..], &reopen[..]] {
        let mut absent = args.to_vec();
        absent.push("--json");
        let out = room.request(None, &absent);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "seat_required");

        let mut ghost = room.command();
        ghost
            .env("CLAUDE_CODE_SESSION_ID", "session-ghost")
            .args(["request", "--room", "trial"])
            .args(&absent);
        let out = ghost.output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "seat_required");
    }

    assert_eq!(room.json(None, &["list"]), before);
    assert_eq!(room.json(None, &["show", settled_id]), answer);
    assert_eq!(mail, (room.inbox(CHIEF).len(), room.inbox(CAPTAIN).len()));
}

#[test]
fn carry_preserves_open_history_and_maps_missing_holders() {
    let room = Room::new(&[CHIEF, CAPTAIN, WORKER]);
    room.apply_roster();
    let opened = room.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap();
    room.json(
        Some(CAPTAIN),
        &["advise", id, "--recommend", "b", "--note", "context"],
    );
    let closed = room.json(Some(CAPTAIN), OPEN);
    let closed_id = closed["id"].as_str().unwrap();
    room.json(
        Some(CAPTAIN),
        &[
            "settle",
            closed_id,
            "--option",
            "a",
            "--admiral",
            "--source",
            "chat",
        ],
    );
    success(
        room.command()
            .args(["mail", "join", CHIEF, "--room", "tomorrow"])
            .output()
            .unwrap(),
    );
    let roster = json!({
        "version": 2,
        "seats": [{"name": CHIEF, "role": "chief", "host": "claude-desktop"}],
        "routes": []
    });
    let mut command = room.command();
    command.args(["roster", "apply", "--room", "tomorrow"]);
    success(run_with_input(&mut command, &roster));
    let carry = || {
        parse(
            room.command()
                .args([
                    "request", "carry", "--room", "tomorrow", "--from", "trial", "--as", CHIEF,
                    "--json",
                ])
                .output()
                .unwrap(),
        )
    };
    let carried = carry();
    assert_eq!(carried.as_array().unwrap().len(), 1);
    assert_eq!(carried[0]["id"], id);
    assert_eq!(carried[0]["holder"], "admiral");
    assert_eq!(carried[0]["holder_kind"], "admiral");
    assert_eq!(carried[0]["advice"][0]["note"], "context");
    assert_eq!(admiral_mail(&room, "tomorrow", id).len(), 1);
    assert_eq!(carry(), json!([]));
}

fn admiral_mail(room: &Room, name: &str, id: &str) -> Vec<String> {
    let snapshot = room.store(name).read().unwrap();
    snapshot
        .messages()
        .unread("admiral")
        .unwrap()
        .into_iter()
        .filter(|message| message.body.contains(id))
        .map(|message| message.body)
        .collect()
}

#[test]
fn carry_restores_the_admiral_inbox_entry_and_settling_clears_only_the_destination() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let opened = room.json(Some(CHIEF), OPEN);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["holder"], "admiral");
    assert_eq!(admiral_mail(&room, "trial", id).len(), 1);

    success(
        room.command()
            .env("CLAUDE_CODE_SESSION_ID", "session-tomorrow-chief")
            .args(["mail", "join", CHIEF, "--room", "tomorrow"])
            .output()
            .unwrap(),
    );
    let roster = json!({
        "version": 2,
        "seats": [{"name": CHIEF, "role": "chief", "host": "claude-desktop"}],
        "routes": []
    });
    let mut command = room.command();
    command.args(["roster", "apply", "--room", "tomorrow"]);
    success(run_with_input(&mut command, &roster));
    let carry = || {
        parse(
            room.command()
                .args([
                    "request", "carry", "--room", "tomorrow", "--from", "trial", "--as", CHIEF,
                    "--json",
                ])
                .output()
                .unwrap(),
        )
    };
    assert_eq!(carry()[0]["id"], id);
    assert_eq!(carry(), json!([]));

    let waiting = parse(
        room.command()
            .args([
                "request",
                "list",
                "--room",
                "tomorrow",
                "--waiting",
                "admiral",
                "--json",
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(waiting[0]["id"], id);
    let destination = admiral_mail(&room, "tomorrow", id);
    assert_eq!(destination.len(), 1, "{destination:?}");
    assert_carried_sender(&room, id);

    success(
        room.command()
            .env("CLAUDE_CODE_SESSION_ID", "session-tomorrow-chief")
            .args([
                "request",
                "settle",
                id,
                "--room",
                "tomorrow",
                "--option",
                "a",
                "--admiral",
                "--source",
                "chat",
            ])
            .output()
            .unwrap(),
    );
    assert!(admiral_mail(&room, "tomorrow", id).is_empty());
    assert_eq!(admiral_mail(&room, "trial", id).len(), 1);
}

/// The carried envelope names the operator's seat, never the roster's chief who took no part.
fn assert_carried_sender(room: &Room, id: &str) {
    let mail = |args: &[&str]| {
        let mut command = room.command();
        command.args(["mail", "--room", "tomorrow"]).args(args);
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
    assert_eq!(senders(&["log", "--json"]), ["admiral"]);
    assert_eq!(senders(&["inbox", "--json"]), ["admiral"]);
    let text = mail(&["inbox"]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(
        text.stdout.contains(id) && !text.stdout.contains(CHIEF),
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
            {"name": CHIEF, "role": "chief", "host": "claude-desktop"},
            {"name": CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "app", "reports_to": CHIEF},
            {"name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "web", "reports_to": CHIEF},
            {"name": ADVISOR, "role": "advisor", "host": "claude-desktop",
             "reports_to": CHIEF}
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
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    room.apply(&two_workspace_roster());

    // An advisor with no workspace can name one; the default stays `all`.
    let named = room.json(Some(ADVISOR), &with_workspace("web", &[]));
    assert_eq!(named["workspace"], "web");
    assert_eq!(named["holder"], CHIEF);
    let shown = room.json(None, &["show", named["id"].as_str().unwrap()]);
    assert_eq!(shown["workspace"], "web");
    let text = success(room.request(None, &["show", named["id"].as_str().unwrap()]));
    assert!(text.contains("(web)"), "{text}");
    assert_eq!(room.json(Some(ADVISOR), OPEN)["workspace"], "all");

    // The asker's own workspace is the default; an explicit value overrides it.
    assert_eq!(room.json(Some(CAPTAIN), OPEN)["workspace"], "app");
    assert_eq!(
        room.json(Some(CAPTAIN), &with_workspace("web", &[]))["workspace"],
        "web"
    );
    assert_eq!(
        room.json(Some(CAPTAIN), &with_workspace("all", &[]))["workspace"],
        "all"
    );

    // Grants are evaluated against the named workspace, not the asker's own.
    let settle = ["--settle", "a"];
    room.grant("add", ADVISOR, "app");
    room.refuse(
        Some(ADVISOR),
        &with_workspace("web", &settle),
        "not_authorized",
    );
    let covered = room.json(Some(ADVISOR), &with_workspace("app", &settle));
    assert_eq!(covered["workspace"], "app");
    assert_eq!(covered["state"], "settled");
    assert_eq!(covered["settlement"]["seat"], ADVISOR);
}

#[test]
fn a_chief_grant_for_all_settles_a_request_from_any_workspace() {
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN]);
    // The chief sits in a workspace of its own, as a chief staffed from a home workspace does.
    room.apply(&json!({
        "version": 2,
        "seats": [
            {"name": CHIEF, "role": "chief", "host": "claude-desktop", "workspace": "hq"},
            {"name": CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "app", "reports_to": CHIEF},
            {"name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "web", "reports_to": CHIEF}
        ],
        "routes": []
    }));
    room.grant("add", CHIEF, "all");

    let opened = room.json(Some(WEB_CAPTAIN), OPEN);
    assert_eq!(opened["workspace"], "web");
    assert_eq!(opened["holder"], CHIEF);
    let id = opened["id"].as_str().unwrap();

    let settled = room.json(Some(CHIEF), &["settle", id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], CHIEF);
}

/// A captain with `workspace` and `workspaces`, and one with `workspaces` alone.
fn multi_workspace_roster() -> Value {
    json!({
        "version": 3,
        "seats": [
            {"name": CHIEF, "role": "chief", "host": "claude-desktop"},
            {"name": CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "app", "workspaces": ["docs"], "reports_to": CHIEF},
            {"name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspaces": ["web", "site"], "reports_to": CHIEF},
            {"name": ADVISOR, "role": "advisor", "host": "claude-desktop",
             "reports_to": CHIEF}
        ],
        "routes": []
    })
}

#[test]
fn open_and_settle_resolve_every_assigned_workspace_of_a_multi_workspace_seat() {
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    room.apply(&multi_workspace_roster());

    // A secondary and a `workspaces`-only workspace are known; a stranger still is not.
    room.refuse(
        Some(ADVISOR),
        &with_workspace("missing", &[]),
        "unknown_workspace",
    );
    // The default workspace of an asker with only `workspaces` is its first one.
    assert_eq!(room.json(Some(WEB_CAPTAIN), OPEN)["workspace"], "web");

    let secondary = room.json(Some(ADVISOR), &with_workspace("docs", &[]));
    assert_eq!(secondary["workspace"], "docs");
    let only = room.json(Some(ADVISOR), &with_workspace("site", &[]));
    assert_eq!(only["workspace"], "site");
    let secondary_id = secondary["id"].as_str().unwrap();
    let only_id = only["id"].as_str().unwrap();

    // Settling mails the captain assigned the workspace, whichever field assigns it.
    room.grant("add", CHIEF, "docs");
    room.json(Some(CHIEF), &["settle", secondary_id, "--option", "a"]);
    room.assert_mail(CAPTAIN, CHIEF, secondary_id);
    room.grant("add", CHIEF, "site");
    room.json(Some(CHIEF), &["settle", only_id, "--option", "a"]);
    room.assert_mail(WEB_CAPTAIN, CHIEF, only_id);
    assert!(
        room.inbox(CAPTAIN)
            .iter()
            .all(|message| !message["body"].as_str().unwrap().contains(only_id))
    );
}

#[test]
fn open_refuses_an_unknown_workspace_and_changes_nothing() {
    let room = Room::new(&[CHIEF, CAPTAIN, ADVISOR]);
    room.apply(&two_workspace_roster());
    let before = room.inbox(CHIEF).len();
    for workspace in ["missing", "App", ""] {
        let error = room.refuse(
            Some(ADVISOR),
            &with_workspace(workspace, &[]),
            "unknown_workspace",
        );
        assert!(error["error"].as_str().unwrap().contains("`app`"));
    }
    room.refuse(
        Some(ADVISOR),
        &with_workspace("missing", &["--settle", "a"]),
        "unknown_workspace",
    );
    assert_eq!(room.json(None, &["list"]), json!([]));
    assert_eq!(room.inbox(CHIEF).len(), before);
}

#[test]
fn chief_passes_to_its_reports_to_parent_when_set() {
    let room = Room::new(&[CHIEF, CAPTAIN, UPPER_CHIEF]);
    room.apply(&roster(&[
        seat(CHIEF, "chief", Some(UPPER_CHIEF)),
        seat(CAPTAIN, "captain", Some(CHIEF)),
        seat(UPPER_CHIEF, "chief", None),
    ]));

    let opened = room.json(Some(CAPTAIN), OPEN);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["holder"], CHIEF);

    let passed = room.json(Some(CHIEF), &["pass", id]);
    assert_eq!(passed["holder"], UPPER_CHIEF);
    room.assert_mail(UPPER_CHIEF, CHIEF, id);
    assert_eq!(
        room.json(None, &["list", "--waiting", "admiral"]),
        json!([])
    );
}

#[test]
fn parentless_pass_is_refused_and_retries_once_a_parent_is_set() {
    let room = Room::new(&[CHIEF, CAPTAIN, WORKER]);
    room.apply(&roster(&[
        seat(CHIEF, "chief", None),
        seat(CAPTAIN, "captain", None),
        seat(WORKER, "worker", Some(CAPTAIN)),
    ]));
    let opened = room.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();
    assert_eq!(opened["holder"], CAPTAIN);
    let before = room.json(None, &["show", &id]);
    assert_eq!(before["advice"], json!([]));
    let mail_before = (room.inbox(CAPTAIN).len(), room.inbox(CHIEF).len());
    assert_eq!(admiral_mail(&room, "trial", &id).len(), 0);

    let error = room.refuse(Some(CAPTAIN), &["pass", &id], "request_parent_required");
    assert!(
        error["error"].as_str().unwrap().contains("reports_to"),
        "{error}"
    );
    room.refuse(
        Some(CAPTAIN),
        &["pass", &id, "--recommend", "b", "--note", "context"],
        "request_parent_required",
    );
    assert_eq!(room.json(None, &["show", &id]), before);
    assert_eq!(room.json(None, &["list"]), json!([before]));
    assert_eq!(
        (room.inbox(CAPTAIN).len(), room.inbox(CHIEF).len()),
        mail_before
    );
    assert_eq!(admiral_mail(&room, "trial", &id).len(), 0);

    room.apply(&roster(&[
        seat(CHIEF, "chief", None),
        seat(CAPTAIN, "captain", Some(CHIEF)),
        seat(WORKER, "worker", Some(CAPTAIN)),
    ]));
    let passed = room.json(Some(CAPTAIN), &["pass", &id]);
    assert_eq!(passed["holder"], CHIEF);
    room.assert_mail(CHIEF, CAPTAIN, &id);

    let escalated = room.json(Some(CHIEF), &["pass", &id]);
    assert_eq!(escalated["holder"], "admiral");
    assert_eq!(admiral_mail(&room, "trial", &id).len(), 1);
    let waiting = room.json(None, &["list", "--waiting", "admiral"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["id"], id);

    room.store("trial")
        .write(|tx| {
            let mut request = tx.requests().get(&id)?.unwrap();
            request.state = formation_store::contract::RequestState::Open { holder: None };
            tx.requests().update(&request)?;
            Ok(())
        })
        .unwrap();
    let legacy = room.json(None, &["show", &id]);
    assert_eq!(legacy["holder"], "admiral");
    let waiting = room.json(None, &["list", "--waiting", "admiral"]);
    assert!(
        waiting
            .as_array()
            .unwrap()
            .iter()
            .any(|record| record["id"] == id)
    );
}

/// The holder a request command reports, or the code that refused it.
fn holder_or_refusal(room: &Room, asker: &str, args: &[&str]) -> Result<String, String> {
    let mut args = args.to_vec();
    args.push("--json");
    let out = room.request(Some(asker), &args);
    if out.status.success() {
        let opened: Value = serde_json::from_slice(&out.stdout).unwrap();
        return Ok(opened["holder"].as_str().unwrap().to_owned());
    }
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    Err(error["code"].as_str().unwrap().to_owned())
}

/// One routing row: open as the seat, then pass a request the seat holds.
///
/// A subordinate that reports to the seat opens the request the seat then
/// holds, so each row shows both the open and the pass for that seat alone.
fn routing_row(role: &str, parent: Option<&str>) -> String {
    const CHIEF_SEAT: &str = "chief";
    const UPPER_SEAT: &str = "upper-chief";
    const SUBJECT: &str = "subject";
    const SEEDER: &str = "seeder";
    let mut seats = vec![];
    let (subject, seeder) = if role == "chief" {
        seats.push(seat(SUBJECT, "chief", parent));
        if parent.is_some() {
            seats.push(seat(UPPER_SEAT, "chief", None));
        }
        (SUBJECT, seat(SEEDER, "captain", Some(SUBJECT)))
    } else {
        seats.push(seat(CHIEF_SEAT, "chief", None));
        seats.push(seat(SUBJECT, role, parent));
        (SUBJECT, seat(SEEDER, "worker", Some(SUBJECT)))
    };
    seats.push(seeder);
    let names: Vec<&str> = seats
        .iter()
        .map(|seat| seat["name"].as_str().unwrap())
        .collect();
    let room = Room::new(&names);
    room.apply(&roster(&seats));
    let opened = holder_or_refusal(&room, subject, OPEN);
    let seeded = room.json(Some(SEEDER), OPEN);
    assert_eq!(seeded["holder"], subject, "{role} parent={parent:?}");
    let id = seeded["id"].as_str().unwrap();
    let passed = holder_or_refusal(&room, subject, &["pass", id]);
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

fn holder_or_refusal_v2(
    env: &V2Group,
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

/// One platoon-command (v2) routing row: open as the seat, then pass a request it holds.
fn routing_row_v2(role: &str, parent: Option<&str>) -> String {
    use formation_store::contract::{Request, RequestOption, RequestState};
    use time::OffsetDateTime;

    const GROUP: &str = "g-route";
    const SUBJECT: &str = "subject";

    let env = V2Group::new();
    let mut seats = Vec::new();
    if role == "colonel" {
        seats.push(V2Group::seat(SUBJECT, "colonel", None, parent));
        seats.push(V2Group::seat("captain", "captain", None, Some(SUBJECT)));
        seats.push(V2Group::seat(
            "lieutenant",
            "lieutenant",
            Some("app"),
            Some("captain"),
        ));
    } else {
        seats.push(V2Group::seat("colonel", "colonel", None, Some("general")));
        seats.push(V2Group::seat("captain", "captain", None, Some("colonel")));
        seats.push(V2Group::seat(
            "lieutenant",
            "lieutenant",
            Some("app"),
            Some("captain"),
        ));
        seats.push(V2Group::seat(
            "sergeant",
            "sergeant",
            Some("app"),
            Some("lieutenant"),
        ));
        if role != "private" {
            let ws = matches!(role, "lieutenant" | "sergeant").then_some("app");
            seats.push(V2Group::seat(SUBJECT, role, ws, parent));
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
        let opened = holder_or_refusal_v2(&env, None, Some(GROUP), &open_args);
        let passed =
            holder_or_refusal_v2(&env, None, Some(GROUP), &["--as", "private", "pass", "r-1"]);
        (opened, passed)
    } else {
        let sess = format!("sess-{SUBJECT}");
        let opened = holder_or_refusal_v2(&env, Some(&sess), Some(GROUP), OPEN);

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
        let passed = holder_or_refusal_v2(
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
        "| {role} (v2) | {parent} | {} | {} |\n",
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
        ("chief", None),
        ("chief", Some("upper-chief")),
        ("captain", None),
        ("captain", Some("chief")),
        ("advisor", None),
        ("advisor", Some("chief")),
        ("aide", None),
        ("aide", Some("chief")),
        ("lieutenant", None),
        ("lieutenant", Some("chief")),
        ("worker", None),
        ("worker", Some("chief")),
        ("sergeant", None),
        ("sergeant", Some("chief")),
        ("sentry", None),
        ("sentry", Some("chief")),
        ("specialist", None),
        ("specialist", Some("chief")),
    ] {
        table.push_str(&routing_row(role, parent));
    }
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
        table.push_str(&routing_row_v2(role, parent));
    }
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/request-routing.txt", &table)
        .unwrap();
}

fn piped_request(room: &Room, seat: Option<&str>, format: Option<&str>, args: &[&str]) -> Output {
    let mut cmd = room.command();
    cmd.arg("request");
    if let Some(seat) = seat {
        cmd.env("CLAUDE_CODE_SESSION_ID", format!("session-{seat}"));
    } else {
        cmd.args(["--room", "trial"]);
    }
    cmd.args(args);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    cmd.output().unwrap()
}

fn terminal_request(
    room: &Room,
    seat: Option<&str>,
    format: Option<&str>,
    args: &[&str],
) -> support::OnTerminal {
    let mut cmd = room.command();
    cmd.arg("request");
    if let Some(seat) = seat {
        cmd.env("CLAUDE_CODE_SESSION_ID", format!("session-{seat}"));
    } else {
        cmd.args(["--room", "trial"]);
    }
    cmd.args(args);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    support::on_terminal(cmd)
}

/// Refuse a terminal call with `code`: exit 1, nothing on stdout, the error as JSON on stderr.
fn refuse_on_terminal(room: &Room, args: &[&str], code: &str) {
    let out = terminal_request(room, None, None, args);
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    let error: Value = serde_json::from_str(&out.stderr).unwrap();
    assert_eq!(error["code"], code, "{error}");
}

#[test]
fn piped_format_json_selects_the_json_document_and_refusal() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let opened = room.json(Some(CAPTAIN), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();
    let expected = room.json(None, &["list"]);

    let out = piped_request(&room, None, Some("json"), &["list"]);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed, expected);
    assert_eq!(listed[0]["id"], id);

    let out = piped_request(
        &room,
        Some(CAPTAIN),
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
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    room.json(Some(CAPTAIN), OPEN);
    let expected = room.json(None, &["list"]);

    let out = piped_request(&room, None, Some("human"), &["list", "--json"]);
    assert!(out.status.success(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed, expected);

    let terminal = terminal_request(&room, None, Some("human"), &["list", "--json"]);
    assert!(terminal.status.success(), "{}", terminal.stderr);
    let listed: Value = serde_json::from_str(&terminal.stdout).unwrap();
    assert_eq!(listed, expected);

    let human = piped_request(&room, None, Some("human"), &["list"]);
    assert!(human.status.success(), "{human:?}");
    assert!(serde_json::from_slice::<Value>(&human.stdout).is_err());
    assert!(String::from_utf8(human.stdout).unwrap().contains('\t'));
}

#[test]
fn automatic_list_stays_a_table_on_a_terminal_and_rows_in_a_pipe() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let opened = room.json(Some(CAPTAIN), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();

    for format in [None, Some("auto"), Some("pretty"), Some("")] {
        let out = piped_request(&room, None, format, &["list"]);
        assert!(out.status.success(), "{format:?} {out:?}");
        assert!(out.stderr.is_empty(), "{format:?} {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(serde_json::from_str::<Value>(&text).is_err());
        let row = text.lines().next().unwrap();
        assert_eq!(row.split('\t').count(), 11, "{format:?} {row}");
        assert!(row.contains(&id), "{format:?} {row}");

        let terminal = terminal_request(&room, None, format, &["list"]);
        assert!(terminal.status.success(), "{format:?} {}", terminal.stderr);
        assert!(terminal.stdout.contains("ID"), "{format:?}");
        assert!(terminal.stdout.contains(&id), "{format:?}");
        assert!(serde_json::from_str::<Value>(&terminal.stdout).is_err());
    }
}

fn two_chief_roster() -> Value {
    json!({
        "version": 2,
        "seats": [
            {"name": CHIEF, "role": "chief", "host": "claude-desktop"},
            {"name": UPPER_CHIEF, "role": "chief", "host": "claude-desktop"},
            {"name": CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "app", "reports_to": CHIEF},
            {"name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "web", "reports_to": UPPER_CHIEF}
        ],
        "routes": []
    })
}

fn ids(listed: &Value) -> Vec<&str> {
    listed
        .as_array()
        .unwrap()
        .iter()
        .map(|request| request["id"].as_str().unwrap())
        .collect()
}

#[test]
fn list_shows_each_askers_chief_filters_by_it_and_puts_blocking_first() {
    let room = Room::new(&[CHIEF, UPPER_CHIEF, CAPTAIN, WEB_CAPTAIN]);
    room.apply(&two_chief_roster());
    let calm: Vec<&str> = OPEN
        .iter()
        .copied()
        .filter(|arg| *arg != "--blocking")
        .collect();
    let calm_app = room.json(Some(CAPTAIN), &calm)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let calm_web = room.json(Some(WEB_CAPTAIN), &calm)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let blocking_app = room.json(Some(CAPTAIN), OPEN)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // A chief is its own division's chief.
    let blocking_chief = room.json(Some(UPPER_CHIEF), OPEN)["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let listed = room.json(None, &["list"]);
    let blocking: Vec<bool> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|request| request["blocking"].as_bool().unwrap())
        .collect();
    assert_eq!(blocking, [true, true, false, false], "{listed}");
    let chief_of = |id: &str| {
        let row = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id);
        row.unwrap()["chief"].as_str().unwrap().to_owned()
    };
    assert_eq!(chief_of(&calm_app), CHIEF);
    assert_eq!(chief_of(&blocking_app), CHIEF);
    assert_eq!(chief_of(&calm_web), UPPER_CHIEF);
    assert_eq!(chief_of(&blocking_chief), UPPER_CHIEF);

    // Rows from a pipe carry the chief after the holder.
    let rows = success(room.request(None, &["list"]));
    for line in rows.lines() {
        let cells: Vec<&str> = line.split('\t').collect();
        assert_eq!(cells.len(), 12, "{line}");
        let expected = if cells[0] == calm_app || cells[0] == blocking_app {
            CHIEF
        } else {
            UPPER_CHIEF
        };
        assert_eq!(cells[3], expected, "{line}");
    }

    // `--chief` keeps one division, blocking first, and combines with the other filters.
    let mine = room.json(None, &["list", "--chief", CHIEF]);
    assert_eq!(ids(&mine), [blocking_app.as_str(), calm_app.as_str()]);
    let theirs = room.json(None, &["list", "--chief", UPPER_CHIEF]);
    assert_eq!(ids(&theirs), [blocking_chief.as_str(), calm_web.as_str()]);
    assert_eq!(room.json(None, &["list", "--chief", CAPTAIN]), json!([]));
    let waiting = room.json(
        None,
        &["list", "--chief", UPPER_CHIEF, "--waiting", "admiral"],
    );
    assert_eq!(ids(&waiting), [blocking_chief.as_str()]);
    let waiting = room.json(None, &["list", "--chief", CHIEF, "--waiting", "admiral"]);
    assert_eq!(waiting, json!([]));
    let since = room.json(
        None,
        &["list", "--chief", CHIEF, "--since", "2999-01-01T00:00:00Z"],
    );
    assert_eq!(since, json!([]));
    let since = room.json(
        None,
        &["list", "--chief", CHIEF, "--since", "2000-01-01T00:00:00Z"],
    );
    assert_eq!(ids(&since).len(), 2);
    room.json(
        Some(UPPER_CHIEF),
        &[
            "settle",
            &calm_web,
            "--option",
            "a",
            "--admiral",
            "--source",
            "operator chat",
        ],
    );
    let settled = room.json(
        None,
        &["list", "--chief", UPPER_CHIEF, "--settled-by", "admiral"],
    );
    assert_eq!(ids(&settled), [calm_web.as_str()]);
    let none = room.json(None, &["list", "--chief", CHIEF, "--settled-by", "admiral"]);
    assert_eq!(none, json!([]));

    // An asker the roster no longer places under any chief has none, shown as `-`.
    let mut thinner = two_chief_roster();
    thinner["seats"].as_array_mut().unwrap().pop();
    room.apply(&thinner);
    let orphaned = room.json(None, &["list", "--chief", UPPER_CHIEF]);
    assert_eq!(ids(&orphaned), [blocking_chief.as_str()]);
    let rows = success(room.request(None, &["list"]));
    let row = rows
        .lines()
        .find(|line| line.starts_with(&calm_web))
        .unwrap();
    assert_eq!(row.split('\t').nth(3), Some("-"), "{row}");

    // The table names the column on a terminal.
    let terminal = terminal_request(&room, None, Some("human"), &["list"]);
    assert!(terminal.status.success(), "{}", terminal.stderr);
    let header = terminal.stdout.lines().next().unwrap();
    assert!(
        header.contains("HOLDER") && header.contains("CHIEF"),
        "{header}"
    );
    assert!(header.find("HOLDER") < header.find("CHIEF"), "{header}");
}

#[test]
fn list_with_one_chief_has_no_chief_column_and_still_filters() {
    let room = Room::new(&[CHIEF, CAPTAIN, ADVISOR]);
    room.apply_roster();
    let app = room.json(Some(CAPTAIN), OPEN)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let advisor = room.json(Some(ADVISOR), OPEN)["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let listed = room.json(None, &["list"]);
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("chief").is_none())
    );
    let terminal = terminal_request(&room, None, Some("human"), &["list"]);
    assert!(terminal.status.success(), "{}", terminal.stderr);
    assert!(!terminal.stdout.contains("CHIEF"), "{}", terminal.stdout);

    // The room's only chief commands every seat.
    let mine = room.json(None, &["list", "--chief", CHIEF]);
    let mut got = ids(&mine);
    got.sort_unstable();
    let mut want = [app.as_str(), advisor.as_str()];
    want.sort_unstable();
    assert_eq!(got, want);
    assert_eq!(
        room.json(None, &["list", "--chief", UPPER_CHIEF]),
        json!([])
    );
}

#[test]
fn open_records_bound_workspaces_defaults_to_askers_and_refuses_unknown() {
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    room.apply(&two_workspace_roster());

    // Without `--binds`, the request binds its own target workspace and text output omits `binds`.
    let single = room.json(Some(CAPTAIN), OPEN);
    let single_id = single["id"].as_str().unwrap();
    assert_eq!(single["workspace"], "app");
    assert_eq!(single["binds"], json!(["app"]));
    let single_text = success(room.request(None, &["show", single_id]));
    assert!(!single_text.contains("binds     "), "{single_text}");
    assert_eq!(
        room.json(None, &["show", single_id])["binds"],
        json!(["app"])
    );

    // Without `--binds` and with `--workspace`, the request binds that target workspace.
    let targeted = room.json(Some(ADVISOR), &with_workspace("web", &[]));
    let targeted_id = targeted["id"].as_str().unwrap();
    assert_eq!(targeted["workspace"], "web");
    assert_eq!(targeted["binds"], json!(["web"]));
    let targeted_text = success(room.request(None, &["show", targeted_id]));
    assert!(!targeted_text.contains("binds     "), "{targeted_text}");

    // Repeatable `--binds` stores each workspace once in order; text and JSON both print them.
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web", "--binds", "app"]);
    let multi = room.json(Some(CAPTAIN), &multi_args);
    let multi_id = multi["id"].as_str().unwrap();
    assert_eq!(multi["workspace"], "app");
    assert_eq!(multi["binds"], json!(["app", "web"]));
    let multi_text = success(room.request(None, &["show", multi_id]));
    assert!(multi_text.contains("binds     app, web\n"), "{multi_text}");
    assert_eq!(
        room.json(None, &["show", multi_id])["binds"],
        json!(["app", "web"])
    );
    let listed = room.json(None, &["list"]);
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
    let other = room.json(Some(CAPTAIN), &other_args);
    let other_id = other["id"].as_str().unwrap();
    assert_eq!(other["workspace"], "app");
    assert_eq!(other["binds"], json!(["web"]));
    let other_text = success(room.request(None, &["show", other_id]));
    assert!(other_text.contains("binds     web\n"), "{other_text}");

    // Unknown bound workspace is refused without storing a request or mailing the chief.
    let before_count = room.json(None, &["list"]).as_array().unwrap().len();
    let before_mail = room.inbox(CHIEF).len();
    let mut bad_args = OPEN.to_vec();
    bad_args.extend(["--binds", "app", "--binds", "missing"]);
    let error = room.refuse(Some(CAPTAIN), &bad_args, "unknown_workspace");
    assert!(
        error["error"].as_str().unwrap().contains("`app`"),
        "{error}"
    );
    assert_eq!(
        room.json(None, &["list"]).as_array().unwrap().len(),
        before_count
    );
    assert_eq!(room.inbox(CHIEF).len(), before_mail);

    // `request carry` preserves `binds` into the next room.
    room.join_in(CHIEF, "next");
    let mut apply_next = room.command();
    apply_next.args(["roster", "apply", "--room", "next"]);
    success(run_with_input(&mut apply_next, &two_workspace_roster()));
    let carried = parse(room.request_in(
        "next",
        None,
        &["carry", "--from", "trial", "--as", CHIEF, "--json"],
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
fn room_wide_bindings_require_the_admiral_even_with_a_room_grant() {
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    room.apply(&two_workspace_roster());
    room.grant("add", CHIEF, "all");
    room.grant("withhold", CHIEF, "web");

    let mut args = OPEN.to_vec();
    args.extend(["--binds", "app", "--binds", "all"]);
    let opened = room.json(Some(CAPTAIN), &args);
    let id = opened["id"].as_str().unwrap();
    let before = room.json(None, &["show", id]);
    room.refuse(
        Some(CHIEF),
        &["settle", id, "--option", "a"],
        "room_wide_binding",
    );
    assert_eq!(room.json(None, &["show", id]), before);

    let mut self_settle = args.clone();
    self_settle.extend(["--settle", "a"]);
    room.refuse(Some(CAPTAIN), &self_settle, "room_wide_binding");

    // A record predating binding lists falls back to its room-wide target.
    let legacy = room.json(Some(ADVISOR), OPEN);
    let legacy_id = legacy["id"].as_str().unwrap();
    // The store never writes `binds` on update, so the pre-binding row is
    // written directly and read back raw.
    let mut python = room.0.command("python3");
    python
        .args([
            "-c",
            "import sqlite3 as s,sys,json; c=s.connect(sys.argv[1]); \
             c.execute(\"UPDATE room_request SET binds='[]' WHERE id=?\",(sys.argv[2],)); \
             c.commit(); print(json.dumps(c.execute(\
             'SELECT workspace, binds FROM room_request WHERE id=?',(sys.argv[2],)).fetchone()))",
        ])
        .arg(room.0.path().join("rooms/trial/inbox.sqlite3"))
        .arg(legacy_id);
    let out = support::SpawnedChild::spawn(&mut python).wait_within(Duration::from_secs(30));
    assert!(out.status.success(), "{out:?}");
    let raw: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(raw, json!(["all", "[]"]));
    room.refuse(
        Some(CHIEF),
        &["settle", legacy_id, "--option", "a"],
        "room_wide_binding",
    );
    let settled = room.json(
        Some(CHIEF),
        &[
            "settle",
            legacy_id,
            "--option",
            "a",
            "--admiral",
            "--source",
            "chat",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "admiral");
    let settled = room.json(
        Some(CHIEF),
        &[
            "settle",
            id,
            "--option",
            "a",
            "--admiral",
            "--source",
            "chat",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "admiral");
}

#[test]
fn settle_requires_covering_grant_in_every_bound_workspace() {
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    room.apply(&two_workspace_roster());

    // Captain's catalog default for `land` covers `app` only, not `web`.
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
    let error = room.refuse(Some(CAPTAIN), &open_land, "not_authorized");
    assert!(
        error["error"].as_str().unwrap().contains("`web`"),
        "{error}"
    );
    assert_eq!(room.json(None, &["list"]), json!([]));

    // Chief granted `design` in `app` only cannot settle a request binding `app` and `web`.
    room.grant("add", CHIEF, "app");
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);
    let opened = room.json(Some(CAPTAIN), &multi_args);
    let id = opened["id"].as_str().unwrap();

    let error = room.refuse(
        Some(CHIEF),
        &["settle", id, "--option", "a"],
        "not_authorized",
    );
    assert!(
        error["error"].as_str().unwrap().contains("`web`"),
        "{error}"
    );
    assert_eq!(room.json(None, &["show", id])["state"], "open");

    // Once covered in `web` too, the chief settles it and both limits are recorded. A limit is
    // one field: a line break or tab in it cannot start a row of its own.
    room.grant_with_limit("add", CHIEF, "web", "web limit\nsecond line\tend");
    let settled = room.json(Some(CHIEF), &["settle", id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], CHIEF);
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

    let shown = room.text(None, &["show", id]);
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
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    room.apply(&two_workspace_roster());
    room.grant_with_limit("add", CHIEF, "app", "app limit");
    room.grant_with_limit("add", CHIEF, "web", "web limit");

    let mut settled = Vec::new();
    for (record, binds) in [
        ("order-ref-1", ["app", "web"]),
        ("order-ref-2", ["web", "app"]),
    ] {
        let mut args = OPEN.to_vec();
        args[4] = record;
        args.extend(["--binds", binds[0], "--binds", binds[1]]);
        let opened = room.json(Some(CAPTAIN), &args);
        let id = opened["id"].as_str().unwrap();
        let done = room.json(Some(CHIEF), &["settle", id, "--option", "a"]);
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

#[test]
fn cross_division_request_refuses_chief_settle_takes_other_chief_advice_and_passes_to_admiral() {
    let room = Room::new(&[CHIEF, UPPER_CHIEF, CAPTAIN, WEB_CAPTAIN]);
    room.apply(&two_chief_roster());
    // Rank grant to `chief` for `all` covers each chief inside its own division only.
    room.grant("add", "chief", "all");

    // Single-division request is still settled by its own chief.
    let single = room.json(Some(CAPTAIN), OPEN);
    let single_id = single["id"].as_str().unwrap();
    let settled_single = room.json(Some(CHIEF), &["settle", single_id, "--option", "a"]);
    assert_eq!(settled_single["state"], "settled");
    assert_eq!(settled_single["settlement"]["seat"], CHIEF);

    // Request binding both divisions is held by the asker's chief (`CHIEF`).
    let mut multi_args = OPEN.to_vec();
    multi_args[4] = "multi-ref";
    multi_args.extend(["--binds", "app", "--binds", "web"]);
    let opened = room.json(Some(CAPTAIN), &multi_args);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["holder"], CHIEF);
    assert_eq!(opened["binds"], json!(["app", "web"]));

    // Neither chief's reach covers both divisions, so both are refused with `not_authorized`.
    let chief_err = room.refuse(
        Some(CHIEF),
        &["settle", id, "--option", "a"],
        "not_authorized",
    );
    assert!(
        chief_err["error"].as_str().unwrap().contains("`web`"),
        "{chief_err}"
    );
    let other_err = room.refuse(
        Some(UPPER_CHIEF),
        &["settle", id, "--option", "b"],
        "not_authorized",
    );
    assert!(
        other_err["error"].as_str().unwrap().contains("`app`"),
        "{other_err}"
    );

    // The other bound chief advises on it; holder stays `CHIEF` and `CHIEF` is mailed.
    let advised = room.json(
        Some(UPPER_CHIEF),
        &[
            "advise",
            id,
            "--recommend",
            "b",
            "--note",
            "Web needs the shared service",
        ],
    );
    assert_eq!(advised["holder"], CHIEF);
    assert_eq!(advised["advice"].as_array().unwrap().len(), 1);
    assert_eq!(advised["advice"][0]["seat"], UPPER_CHIEF);
    room.assert_mail(CHIEF, UPPER_CHIEF, id);

    // The holding chief passes it to the admiral with its own recommendation.
    let passed = room.json(
        Some(CHIEF),
        &[
            "pass",
            id,
            "--recommend",
            "a",
            "--note",
            "App prefers keeping it local",
        ],
    );
    assert_eq!(passed["holder"], "admiral");
    assert_eq!(passed["advice"].as_array().unwrap().len(), 2);
    assert_eq!(passed["advice"][0]["seat"], UPPER_CHIEF);
    assert_eq!(passed["advice"][1]["seat"], CHIEF);

    // The admiral settles the cross-division request from the terminal.
    let terminal = terminal_request(&room, None, Some("json"), &["settle", id, "--option", "a"]);
    assert!(terminal.status.success(), "{}", terminal.stderr);
    let settled: Value = serde_json::from_str(&terminal.stdout).unwrap();
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], "admiral");
    assert_eq!(settled["binds"], json!(["app", "web"]));
}

fn settlement_envelopes(room: &Room, seat: &str, sender: &str, id: &str) -> Vec<Value> {
    room.inbox(seat)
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
fn settle_two_workspaces_mails_asker_bound_captains_and_bound_chiefs_once_each() {
    let room = Room::new(&[CHIEF, UPPER_CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    let mut divided = two_chief_roster();
    divided["seats"].as_array_mut().unwrap().push(json!({
        "name": ADVISOR,
        "role": "advisor",
        "host": "claude-desktop",
        "reports_to": CHIEF
    }));
    room.apply(&divided);

    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);

    // Distinct asker (advisor): asker, both bound captains, and both bound division chiefs each
    // receive one envelope carrying the request id.
    multi_args[4] = "advisor-ref";
    let from_advisor = room.json(Some(ADVISOR), &multi_args);
    let advisor_id = from_advisor["id"].as_str().unwrap();
    let terminal = terminal_request(
        &room,
        None,
        Some("json"),
        &["settle", advisor_id, "--option", "a"],
    );
    assert!(terminal.status.success(), "{}", terminal.stderr);
    for seat in [ADVISOR, CAPTAIN, WEB_CAPTAIN, CHIEF, UPPER_CHIEF] {
        let envelopes = settlement_envelopes(&room, seat, "admiral", advisor_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }

    // Captain who is also the asker gets one envelope, not two; unbound advisor gets none.
    multi_args[4] = "captain-ref";
    let from_captain = room.json(Some(CAPTAIN), &multi_args);
    let captain_id = from_captain["id"].as_str().unwrap();
    room.json(
        Some(CHIEF),
        &[
            "settle",
            captain_id,
            "--option",
            "b",
            "--admiral",
            "--source",
            "chief chat",
        ],
    );
    for seat in [CAPTAIN, WEB_CAPTAIN, CHIEF, UPPER_CHIEF] {
        let envelopes = settlement_envelopes(&room, seat, "admiral", captain_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&room, ADVISOR, "admiral", captain_id).is_empty());

    // Chief who is also the asker gets one envelope, not two.
    multi_args[4] = "chief-ref";
    let from_chief = room.json(Some(CHIEF), &multi_args);
    let chief_id = from_chief["id"].as_str().unwrap();
    let terminal = terminal_request(
        &room,
        None,
        Some("json"),
        &["settle", chief_id, "--option", "a"],
    );
    assert!(terminal.status.success(), "{}", terminal.stderr);
    for seat in [CHIEF, CAPTAIN, WEB_CAPTAIN, UPPER_CHIEF] {
        let envelopes = settlement_envelopes(&room, seat, "admiral", chief_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&room, ADVISOR, "admiral", chief_id).is_empty());
}

#[test]
fn delegated_settle_mails_bound_workspaces_once_per_seat_and_skips_unjoined() {
    let room = Room::new(&[CHIEF, CAPTAIN, WEB_CAPTAIN, ADVISOR]);
    room.apply(&two_workspace_roster());
    room.grant("add", CHIEF, "all");

    // Two workspaces in one division: asker/captain, other bound captain, and their shared chief
    // each get one envelope from the settling chief.
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);
    let opened = room.json(Some(CAPTAIN), &multi_args);
    let id = opened["id"].as_str().unwrap();
    room.json(Some(CHIEF), &["settle", id, "--option", "a"]);

    for seat in [CAPTAIN, WEB_CAPTAIN, CHIEF] {
        let envelopes = settlement_envelopes(&room, seat, CHIEF, id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&room, ADVISOR, CHIEF, id).is_empty());

    // An admiral settlement binding `all` reaches every captain and chief once each.
    let mut all_args = OPEN.to_vec();
    all_args[4] = "all-ref";
    let all_opened = room.json(Some(ADVISOR), &all_args);
    let all_id = all_opened["id"].as_str().unwrap();
    room.json(
        Some(CHIEF),
        &[
            "settle",
            all_id,
            "--option",
            "b",
            "--admiral",
            "--source",
            "chat",
        ],
    );
    for seat in [ADVISOR, CAPTAIN, WEB_CAPTAIN, CHIEF] {
        let envelopes = settlement_envelopes(&room, seat, "admiral", all_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }

    // An unjoined bound captain on the roster does not fail settlement.
    let partial = Room::new(&[CHIEF, CAPTAIN]);
    partial.apply(&two_workspace_roster());
    partial.grant("add", CHIEF, "all");
    let partial_opened = partial.json(Some(CAPTAIN), &multi_args);
    let partial_id = partial_opened["id"].as_str().unwrap();
    let settled = partial.json(Some(CHIEF), &["settle", partial_id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    for seat in [CAPTAIN, CHIEF] {
        let envelopes = settlement_envelopes(&partial, seat, CHIEF, partial_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
}

#[test]
fn settle_one_workspace_mails_asker_captain_and_captains_chief() {
    let room = Room::new(&[CHIEF, UPPER_CHIEF, CAPTAIN, WEB_CAPTAIN, WORKER]);
    let mut divided = two_chief_roster();
    // Peer chiefs carry roster workspaces of their own: `CHIEF` sits in the
    // shared `hq` checkout while `UPPER_CHIEF` was started from the other
    // division's `app` checkout, yet commands only `web`. Neither workspace
    // places a chief in its own division.
    for seat in divided["seats"].as_array_mut().unwrap() {
        if seat["name"] == CHIEF {
            seat["workspace"] = json!("hq");
        } else if seat["name"] == UPPER_CHIEF {
            seat["workspace"] = json!("app");
        }
    }
    divided["seats"].as_array_mut().unwrap().push(json!({
        "name": WORKER,
        "role": "worker",
        "host": "headless",
        "workspace": "app",
        "reports_to": CAPTAIN
    }));
    room.apply(&divided);
    room.grant("add", CHIEF, "app");

    // Worker opens in `app`; captain passes to chief; chief settles under grant.
    // Asker (`WORKER`), `app`'s captain (`CAPTAIN`), and that captain's chief (`CHIEF`) each
    // receive one envelope carrying the request id; the other division receives nothing.
    let opened = room.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap();
    room.json(Some(CAPTAIN), &["pass", id]);
    room.json(Some(CHIEF), &["settle", id, "--option", "a"]);

    for seat in [WORKER, CAPTAIN, CHIEF] {
        let envelopes = settlement_envelopes(&room, seat, CHIEF, id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    for seat in [WEB_CAPTAIN, UPPER_CHIEF] {
        assert!(
            settlement_envelopes(&room, seat, CHIEF, id).is_empty(),
            "{seat} should not receive mail for unbound workspace"
        );
    }
}

fn open_on<'a>(record: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = OPEN.to_vec();
    args[4] = record;
    args.extend(extra);
    args
}

fn admiral_settle(room: &Room, id: &str, option: &str) {
    room.json(
        Some(CHIEF),
        &[
            "settle",
            id,
            "--option",
            option,
            "--admiral",
            "--source",
            "operator chat",
        ],
    );
}

#[test]
fn open_on_a_record_with_a_standing_ruling_is_refused_and_prints_it() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let ruled = room.json(Some(CAPTAIN), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    admiral_settle(&room, ruled_id, "a");
    let inbox = room.inbox(CHIEF).len();
    let before = room.json(None, &["list"]);

    let error = room.refuse(Some(CAPTAIN), OPEN, "ruling_exists");
    let message = error["error"].as_str().unwrap();
    for shown in [
        ruled_id,
        "Keep it local",
        "settled by `admiral` with option `a`",
        &format!("--after {ruled_id}"),
    ] {
        assert!(message.contains(shown), "{shown}: {message}");
    }
    // An open that settles at once does not get past the check either.
    room.grant("add", CAPTAIN, "app");
    room.refuse(
        Some(CAPTAIN),
        &open_on("task-ref", &["--settle", "a"]),
        "ruling_exists",
    );
    assert_eq!(room.json(None, &["list"]), before);
    assert_eq!(room.inbox(CHIEF).len(), inbox);

    // Only the same record is checked.
    let other = room.json(Some(CAPTAIN), &open_on("other-ref", &[]));
    assert_eq!(other["state"], "open");

    let events = room.audit("request open");
    let refused = &events[events.len() - 3];
    assert_eq!(refused["status"], "failure");
    assert_eq!(refused["error_code"], "ruling_exists");
    assert_eq!(refused["inputs"]["after"], "absent");
    assert_eq!(refused["inputs"]["record"], "redacted");
}

#[test]
fn after_opens_a_follow_up_only_by_naming_the_newest_standing_ruling() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    // Two requests on one record are open together, so no ruling stands when each opens.
    let first = room.json(Some(CAPTAIN), OPEN);
    let second = room.json(Some(CAPTAIN), OPEN);
    let (first_id, second_id) = (
        first["id"].as_str().unwrap(),
        second["id"].as_str().unwrap(),
    );
    // The later settlement is the newest, whatever the order they opened in.
    admiral_settle(&room, second_id, "b");
    admiral_settle(&room, first_id, "a");

    for wrong in [second_id, "req-trial-missing"] {
        let error = room.refuse(
            Some(CAPTAIN),
            &open_on("task-ref", &["--after", wrong]),
            "ruling_exists",
        );
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains(&format!("--after {first_id}")),
            "{message}"
        );
    }
    let count = room.json(None, &["list"]).as_array().unwrap().len();
    assert_eq!(count, 2);

    let follow_up = room.json(Some(CAPTAIN), &open_on("task-ref", &["--after", first_id]));
    assert_eq!(follow_up["state"], "open");
    assert_eq!(follow_up["holder"], CHIEF);
    assert_eq!(follow_up["record"], "task-ref");
    assert!(follow_up.get("after").is_none(), "{follow_up}");
    room.assert_mail(CHIEF, CAPTAIN, follow_up["id"].as_str().unwrap());

    let events = room.audit("request open");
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
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    room.grant("add", CAPTAIN, "app");
    let ruled = room.json(Some(CAPTAIN), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    admiral_settle(&room, ruled_id, "a");

    let settled = room.json(
        Some(CAPTAIN),
        &open_on("task-ref", &["--settle", "b", "--after", ruled_id]),
    );
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["option"], "b");
}

#[test]
fn a_withdrawn_ruling_does_not_block_and_after_needs_a_standing_one() {
    let room = Room::new(&[CHIEF, CAPTAIN]);
    room.apply_roster();
    let ruled = room.json(Some(CAPTAIN), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    admiral_settle(&room, ruled_id, "a");
    room.json(Some(CHIEF), &["reopen", ruled_id, "--admiral"]);

    // The reopened request holds no ruling, so the record opens as it did before.
    let reopened = room.json(Some(CAPTAIN), OPEN);
    assert_eq!(reopened["state"], "open");
    // Nothing stands to follow, so `--after` is invalid input, not `ruling_exists`.
    room.refuse(
        Some(CAPTAIN),
        &open_on("task-ref", &["--after", ruled_id]),
        "invalid_after",
    );
    room.grant("add", CAPTAIN, "app");
    room.refuse(
        Some(CAPTAIN),
        &open_on(
            "fresh-ref",
            &["--settle", "a", "--after", "req-trial-missing"],
        ),
        "invalid_after",
    );
    assert_eq!(room.json(None, &["list"]).as_array().unwrap().len(), 2);

    let events = room.audit("request open");
    let refused = events.last().unwrap();
    assert_eq!(refused["error_code"], "invalid_after");
    assert_eq!(refused["inputs"]["after"], "redacted");
    assert!(!refused.to_string().contains("req-trial-missing"));
}

#[test]
fn carry_gives_orphaned_requests_to_the_askers_division_chief_or_admiral() {
    let old_chief = "old-chief";
    let old_sergeant = "old-sergeant";
    let web_worker = "web-worker";
    let gone_captain = "gone-captain";
    let room = Room::new(&[
        old_chief,
        old_sergeant,
        CAPTAIN,
        WEB_CAPTAIN,
        WORKER,
        web_worker,
        gone_captain,
        ADVISOR,
    ]);
    room.apply(&json!({
        "version": 2,
        "seats": [
            {"name": old_chief, "role": "chief", "host": "claude-desktop"},
            {"name": CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "app", "reports_to": old_chief},
            {"name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
             "workspace": "web", "reports_to": old_chief},
            {"name": old_sergeant, "role": "sergeant", "host": "claude-desktop",
             "workspace": "web", "reports_to": WEB_CAPTAIN},
            {"name": WORKER, "role": "worker", "host": "headless",
             "workspace": "app", "reports_to": CAPTAIN},
            {"name": web_worker, "role": "worker", "host": "headless",
             "workspace": "web", "reports_to": old_sergeant},
            {"name": gone_captain, "role": "captain", "host": "claude-desktop",
             "workspace": "gone", "reports_to": old_chief},
            {"name": ADVISOR, "role": "advisor", "host": "claude-desktop",
             "reports_to": old_chief}
        ],
        "routes": []
    }));

    let open_as = |seat: &str, record: &str| {
        room.json(Some(seat), &open_on(record, &[]))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let app_capt_id = open_as(CAPTAIN, "rec-app-capt");
    let web_capt_id = open_as(WEB_CAPTAIN, "rec-web-capt");
    let web_worker_id = open_as(web_worker, "rec-web-worker");
    let gone_capt_id = open_as(gone_captain, "rec-gone-capt");
    let unattached_id = open_as(ADVISOR, "rec-advisor");
    let kept_holder_id = open_as(WORKER, "rec-kept-holder");

    // Destination room with two divisions: CHIEF is listed first, UPPER_CHIEF second.
    // old_chief, old_sergeant and gone_captain all left; ADVISOR stays with no reports_to.
    room.join_in(CHIEF, "divided");
    room.apply_in(
        "divided",
        &json!({
            "version": 2,
            "seats": [
                {"name": CHIEF, "role": "chief", "host": "claude-desktop"},
                {"name": UPPER_CHIEF, "role": "chief", "host": "claude-desktop"},
                {"name": CAPTAIN, "role": "captain", "host": "claude-desktop",
                 "workspace": "app", "reports_to": CHIEF},
                {"name": WORKER, "role": "worker", "host": "headless",
                 "workspace": "app", "reports_to": CAPTAIN},
                {"name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
                 "workspace": "web", "reports_to": UPPER_CHIEF},
                {"name": web_worker, "role": "worker", "host": "headless",
                 "workspace": "web", "reports_to": WEB_CAPTAIN},
                {"name": ADVISOR, "role": "advisor", "host": "claude-desktop"}
            ],
            "routes": []
        }),
    );

    let carried = room.carry_as_admiral("divided");
    let holder_of = |id: &str| -> String {
        carried
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()["holder"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(holder_of(&app_capt_id), CHIEF);
    assert_eq!(holder_of(&web_capt_id), UPPER_CHIEF);
    assert_eq!(holder_of(&web_worker_id), UPPER_CHIEF);
    assert_eq!(holder_of(&gone_capt_id), "admiral");
    assert_eq!(holder_of(&unattached_id), "admiral");
    assert_eq!(holder_of(&kept_holder_id), CAPTAIN);

    // Orphaned requests that went to the admiral appear in its queue and inbox.
    let waiting =
        parse(room.request_in("divided", None, &["list", "--waiting", "admiral", "--json"]));
    let mut waiting_ids = ids(&waiting);
    waiting_ids.sort_unstable();
    let mut expected_admiral = [gone_capt_id.as_str(), unattached_id.as_str()];
    expected_admiral.sort_unstable();
    assert_eq!(waiting_ids, expected_admiral);
    assert_eq!(admiral_mail(&room, "divided", &gone_capt_id).len(), 1);
    assert_eq!(admiral_mail(&room, "divided", &unattached_id).len(), 1);
    assert!(admiral_mail(&room, "divided", &web_capt_id).is_empty());

    // Carrying again is a no-op and duplicates no mail.
    assert_eq!(room.carry_as_admiral("divided"), json!([]));
    assert_eq!(admiral_mail(&room, "divided", &gone_capt_id).len(), 1);

    // In a single-chief room, an asker still on the roster (even without `reports_to`) goes to
    // the sole chief, while a gone asker goes to the admiral.
    room.join_in(CHIEF, "single");
    room.apply_in(
        "single",
        &json!({
            "version": 2,
            "seats": [
                {"name": CHIEF, "role": "chief", "host": "claude-desktop"},
                {"name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
                 "workspace": "web"}
            ],
            "routes": []
        }),
    );
    let single = room.carry_as_admiral("single");
    let single_holder = |id: &str| -> String {
        single
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()["holder"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(single_holder(&web_capt_id), CHIEF);
    assert_eq!(single_holder(&gone_capt_id), "admiral");
    assert_eq!(admiral_mail(&room, "single", &gone_capt_id).len(), 1);
    assert!(admiral_mail(&room, "single", &web_capt_id).is_empty());

    // A captain promoted to chief, whose old holder left, is its own division chief: no chief
    // sits above it, yet the request stays with it and does not go to the admiral.
    room.join_in(CHIEF, "promoted");
    room.apply_in(
        "promoted",
        &json!({
            "version": 2,
            "seats": [
                {"name": CHIEF, "role": "chief", "host": "claude-desktop"},
                {"name": CAPTAIN, "role": "chief", "host": "claude-desktop"},
                {"name": WORKER, "role": "worker", "host": "headless",
                 "workspace": "app", "reports_to": CAPTAIN}
            ],
            "routes": []
        }),
    );
    let promoted = room.carry_as_admiral("promoted");
    let promoted_holder = |id: &str| -> String {
        promoted
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()["holder"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(promoted_holder(&app_capt_id), CAPTAIN);
    assert!(admiral_mail(&room, "promoted", &app_capt_id).is_empty());
}

fn request_mail(room: &Room, room_name: &str, seat: &str, id: &str, verb: &str) -> usize {
    room.store(room_name)
        .read()
        .unwrap()
        .messages()
        .unread(seat)
        .unwrap()
        .iter()
        .filter(|message| message.request_id.as_deref() == Some(id) && message.body.contains(verb))
        .count()
}

#[test]
fn carried_requests_skip_unjoined_asker_and_prior_settler() {
    use formation_store::contract::RequestState;

    let room = Room::new(&[CHIEF, CAPTAIN, WORKER]);
    let mut roster = room.default_roster();
    roster["seats"].as_array_mut().unwrap().push(json!({
        "name": WEB_CAPTAIN, "role": "captain", "host": "claude-desktop",
        "workspace": "web", "reports_to": CHIEF
    }));
    room.apply(&roster);
    let delegated = room.json(
        Some(WORKER),
        &open_on("delegated", &["--binds", "app", "--binds", "web"]),
    );
    let admiral = room.json(
        Some(WORKER),
        &open_on("admiral", &["--binds", "app", "--binds", "web"]),
    );
    let delegated_id = delegated["id"].as_str().unwrap();
    let admiral_id = admiral["id"].as_str().unwrap();

    for seat in [CHIEF, CAPTAIN, WEB_CAPTAIN] {
        room.join_in(seat, "tomorrow");
    }
    room.apply_in("tomorrow", &two_workspace_roster());
    parse(room.request_in(
        "tomorrow",
        None,
        &["carry", "--from", "trial", "--as", CHIEF, "--json"],
    ));
    let mut grant = room.command();
    grant.args([
        "grant",
        "add",
        "--room",
        "tomorrow",
        "--as",
        CAPTAIN,
        "--to",
        CHIEF,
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

    let settled = parse(room.request_in(
        "tomorrow",
        Some(CHIEF),
        &["settle", delegated_id, "--option", "a", "--json"],
    ));
    assert_eq!(settled["state"], "settled");
    for seat in [CHIEF, CAPTAIN, WEB_CAPTAIN] {
        assert_eq!(
            request_mail(&room, "tomorrow", seat, delegated_id, "settled"),
            1
        );
    }
    assert_eq!(
        request_mail(&room, "tomorrow", WORKER, delegated_id, "settled"),
        0
    );

    let settled = parse(room.request_in(
        "tomorrow",
        Some(CHIEF),
        &[
            "settle",
            admiral_id,
            "--option",
            "a",
            "--admiral",
            "--source",
            "chat",
            "--json",
        ],
    ));
    assert_eq!(settled["state"], "settled");
    for seat in [CHIEF, CAPTAIN, WEB_CAPTAIN] {
        assert_eq!(
            request_mail(&room, "tomorrow", seat, admiral_id, "settled"),
            1
        );
    }
    assert_eq!(
        request_mail(&room, "tomorrow", WORKER, admiral_id, "settled"),
        0
    );

    // Model a historical settlement by a seat absent from this room.
    room.store("tomorrow")
        .write(|tx| {
            let mut request = tx.requests().get(admiral_id)?.unwrap();
            if let RequestState::Settled(settlement) = &mut request.state {
                settlement.seat = ADVISOR.to_owned();
            } else {
                panic!("expected settlement");
            }
            tx.requests().update(&request)
        })
        .unwrap();
    let reopened = parse(room.request_in(
        "tomorrow",
        Some(CHIEF),
        &["reopen", admiral_id, "--admiral", "--json"],
    ));
    assert_eq!(reopened["state"], "open");
    for seat in [WORKER, ADVISOR] {
        assert_eq!(
            request_mail(&room, "tomorrow", seat, admiral_id, "reopened"),
            0
        );
    }
    assert_eq!(
        request_mail(&room, "tomorrow", "admiral", admiral_id, "reopened"),
        1
    );

    // Joined asker and prior settler still receive their reopen envelopes.
    room.join_in(WORKER, "tomorrow");
    let reopened = parse(room.request_in(
        "tomorrow",
        Some(CHIEF),
        &["reopen", delegated_id, "--admiral", "--json"],
    ));
    assert_eq!(reopened["state"], "open");
    for seat in [WORKER, CHIEF, "admiral"] {
        assert_eq!(
            request_mail(&room, "tomorrow", seat, delegated_id, "reopened"),
            1
        );
    }
}

#[test]
fn v2_platoon_escalation_chain_advice_and_direct_answers() {
    let env = V2Group::new();
    let group = "g-23";
    let seats = [
        V2Group::seat("0-colonel", "colonel", None, Some("general")),
        V2Group::seat("arch-major", "major", None, Some("0-colonel")),
        V2Group::seat("tools-capt", "captain", None, Some("0-colonel")),
        V2Group::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
        V2Group::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        V2Group::seat("canon-lt", "lieutenant", Some("canon"), Some("0-colonel")),
        V2Group::seat("canon-sgt", "sergeant", Some("canon"), Some("canon-lt")),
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
    // `admiral` is reserved and not a recipient in a v2 group.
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
fn v2_scoped_settlements_refuse_private_ungranted_captain_former_parent_and_bad_session() {
    let env = V2Group::new();
    let group = "g-24";
    let seats = [
        V2Group::seat("0-colonel", "colonel", None, Some("general")),
        V2Group::seat("tools-capt", "captain", None, Some("0-colonel")),
        V2Group::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
        V2Group::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        V2Group::seat(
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
        V2Group::seat("0-colonel", "colonel", None, Some("general")),
        V2Group::seat("tools-capt", "captain", None, Some("0-colonel")),
        V2Group::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
        V2Group::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        V2Group::seat(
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
        &["--cli-version", "2", "mail", "join", "private"],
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
fn v2_cross_group_carry_requires_named_endpoints_and_recomputes_holders() {
    let env = V2Group::new();
    let src = "g-src";
    let dst = "g-dst";

    let src_seats = [
        V2Group::seat("0-colonel", "colonel", None, Some("general")),
        V2Group::seat("tools-capt", "captain", None, Some("0-colonel")),
        V2Group::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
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
        V2Group::seat("0-colonel", "colonel", None, Some("general")),
        V2Group::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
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
fn v2_closed_group_carry_refuses_a_former_colonel_session() {
    use formation_store::contract::{CloseGroup, GroupCloseKind};

    let env = V2Group::new();
    let src = "g-src-closed";
    let dst = "g-dst-closed";
    let seats = [
        V2Group::seat("0-colonel", "colonel", None, Some("general")),
        V2Group::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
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
fn v2_identical_ids_in_different_groups_cannot_leak_state() {
    use formation_store::contract::{Request, RequestOption, RequestState};
    use time::OffsetDateTime;

    let env = V2Group::new();
    let alpha = "g-alpha";
    let beta = "g-beta";
    let seats = [
        V2Group::seat("0-colonel", "colonel", None, Some("general")),
        V2Group::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
        V2Group::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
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
