//! Room authority: the opening chief or the admiral applies, loads, revokes, closes and carries.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[allow(dead_code, reason = "this crate uses the stdin and terminal helpers")]
mod support;

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::process::{Command, Output};
use std::time::Duration;

const CHIEF: &str = "chief-session";

const CAPTAIN: &str = "captain-session";

const STRAY: &str = "stray-session";

const REFUSED: &str = "opening_chief_required";

/// A Formation home whose room `trial` holds a chief, a captain and a seat off the roster.
struct Shift(TempRoot);

impl Shift {
    fn new() -> Self {
        let shift = Self(TempRoot::new("FORMATION").unwrap());
        for (session, seat) in [(CHIEF, "chief"), (CAPTAIN, "captain"), (STRAY, "stray")] {
            shift.join(session, seat, "trial");
        }
        shift
    }

    fn command(&self, session: Option<&str>) -> Command {
        let mut cmd = self.0.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", self.0.path())
            .env_remove("FORMATION_ROOM")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd
    }

    fn run(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Output {
        let mut cmd = self.command(session);
        cmd.args(args);
        support::output_with_input(&mut cmd, self.0.path(), input)
    }

    fn human(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Output {
        let mut cmd = self.command(session);
        cmd.env("FORMATION_FORMAT", "human").args(args);
        support::output_with_input(&mut cmd, self.0.path(), input)
    }

    fn ok(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Value {
        let out = self.run(session, args, input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn refused(&self, session: Option<&str>, args: &[&str], input: &[u8], code: &str) -> Output {
        let out = self.run(session, args, input);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}: {error}");
        out
    }

    fn audit(&self) -> Vec<Value> {
        let mut command = self.0.command("python3");
        command
            .args([
                "-c",
                "import sqlite3 as s,sys,json; print(json.dumps([json.loads(r[0]) for r in \
                 s.connect(sys.argv[1]).execute('SELECT event FROM audit ORDER BY seq')]))",
            ])
            .arg(self.0.path().join("rooms/trial/inbox.sqlite3"));
        let out = support::output_with_input(&mut command, self.0.path(), b"");
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn assert_close_audit_failure(&self, before: usize, expected: &str) {
        let events = self.audit();
        assert_eq!(events.len(), before + 1, "{events:?}");
        let event = events.last().unwrap();
        assert_eq!(event["command"], "roster close");
        assert_eq!(event["status"], "failure");
        assert_eq!(event["error_code"], expected);
    }

    /// Run `args` as the admiral: a terminal call with no session and no seat named.
    fn admiral(&self, args: &[&str], input: &[u8]) {
        let out = self.admiral_run(args, input);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
    }

    /// The admiral's terminal call, whatever its outcome.
    fn admiral_run(&self, args: &[&str], input: &[u8]) -> support::OnTerminal {
        let mut cmd = self.command(None);
        cmd.args(args);
        support::on_terminal_with_input(cmd, self.0.path(), input)
    }

    /// Run `args` as the admiral, which must be refused with `code`; returns the refusal's stderr.
    fn admiral_refused(&self, args: &[&str], input: &[u8], code: &str) -> String {
        let out = self.admiral_run(args, input);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", out.stderr);
        let error: Value = serde_json::from_str(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}: {error}");
        out.stderr
    }

    fn join(&self, session: &str, seat: &str, room: &str) {
        let mut cmd = self.command(Some(session));
        cmd.args(["mail", "join", seat, "--room", room]);
        let out = support::SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
        assert!(out.status.success(), "{out:?}");
    }

    fn apply(&self, session: Option<&str>, room: &str, roster: &Value) -> Output {
        self.run(
            session,
            &["roster", "apply", "--room", room, "--json"],
            &serde_json::to_vec(roster).unwrap(),
        )
    }

    /// The room's roster and its captain's seat card, as a reader sees them.
    fn room_view(&self, room: &str) -> (Value, Value) {
        (
            self.ok(None, &["roster", "show", room, "--json"], b""),
            self.ok(
                None,
                &["card", "show", "captain", "--room", room, "--json"],
                b"",
            ),
        )
    }

    fn requests(&self, room: &str) -> Value {
        self.ok(None, &["request", "list", "--room", room, "--json"], b"")
    }
}

fn roster() -> Value {
    json!({
        "version": 2,
        "seats": [
            {"name": "chief", "role": "chief", "host": "claude-desktop"},
            {"name": "captain", "role": "captain", "host": "codex-desktop",
             "workspace": "site", "reports_to": "chief"}
        ],
        "routes": []
    })
}

fn catalog(rule: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": 2,
        "subjects": [{"name": "files", "covers": "Where scratch files live"}],
        "grants": [{"effect": "withhold", "to": "captain", "class": "direction",
                    "workspace": "site", "source": "house file"}],
        "rules": [{"id": "scratch", "to": "all", "about": ["files"], "rule": rule,
                   "source": "house file"}]
    }))
    .unwrap()
}

fn load(seat: &str) -> [&str; 6] {
    ["house", "load", "--room", "trial", "--as", seat]
}

fn carry(room: &str) -> [&str; 7] {
    [
        "request", "carry", "--room", room, "--from", "trial", "--json",
    ]
}

/// Two chiefs and the captain, with no chief on record as applying the roster.
fn two_chief_roster() -> Value {
    json!({
        "version": 2,
        "seats": [
            {"name": "chief", "role": "chief", "host": "claude-desktop"},
            {"name": "deputy", "role": "chief", "host": "claude-desktop"},
            {"name": "captain", "role": "captain", "host": "codex-desktop",
             "workspace": "site", "reports_to": "chief"}
        ],
        "routes": []
    })
}

/// One closing duty on the captain's seat, which nothing has satisfied.
fn closing_duty_catalog() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": 3,
        "procedure_steps": [
            {"id": "handoff", "instructions": "Record the remaining work.",
             "evidence": "self_report"}],
        "procedures": [
            {"role": "captain", "phase": "close", "scope": "seat", "steps": ["handoff"]}]
    }))
    .unwrap()
}

/// `trial` applied by the admiral from a terminal, so it has no opening chief: two chiefs and
/// no chief on record. The admiral alone keeps it, and a closing duty applies.
fn chiefless_shift() -> Shift {
    let shift = Shift::new();
    shift.admiral(
        &["roster", "apply", "--room", "trial", "--json"],
        &serde_json::to_vec(&two_chief_roster()).unwrap(),
    );
    shift.admiral(
        &["house", "load", "--room", "trial"],
        &closing_duty_catalog(),
    );
    shift
}

/// `roster close` that names `item` as the one unresolved duty, owed to `deputy`.
fn incomplete_close<'a>(item: &'a str, action: &'a str) -> Vec<&'a str> {
    vec![
        "roster",
        "close",
        "--room",
        "trial",
        "--json",
        "--handoff-owner",
        "deputy",
        "--handoff-reason",
        "source outage",
        "--unresolved",
        item,
        "--next-action",
        action,
    ]
}

/// `trial` with its roster applied from the chief's session, so the chief keeps the room.
fn kept_shift() -> Shift {
    let shift = Shift::new();
    let out = shift.apply(Some(CHIEF), "trial", &roster());
    assert!(out.status.success(), "{out:?}");
    shift
}

#[test]
fn roster_views_show_every_assigned_workspace() {
    let shift = Shift::new();
    let mut version_two = roster();
    version_two["seats"][1]["workspace"] = json!("orbit");
    version_two["seats"][1]["workspaces"] = json!(["orbit", "scribe"]);
    let applied = shift.apply(Some(CHIEF), "trial", &version_two);
    assert!(applied.status.success(), "{applied:?}");

    let shown = shift.ok(None, &["roster", "show", "trial", "--json"], b"");
    let captain = shown["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "captain")
        .unwrap();
    assert_eq!(captain["workspace"], "orbit");
    assert_eq!(captain["workspaces"], json!(["orbit", "scribe"]));
    let text = shift.human(None, &["roster", "show", "trial"], b"");
    assert!(text.status.success(), "{text:?}");
    assert!(
        String::from_utf8(text.stdout)
            .unwrap()
            .contains("orbit, scribe")
    );
    let listed = shift.ok(None, &["roster", "list", "--json"], b"");
    let trial = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|room| room["room"] == "trial")
        .unwrap();
    assert_eq!(trial["workspaces"], json!(["orbit", "scribe"]));

    let mut version_three = version_two;
    version_three["version"] = json!(3);
    version_three["seats"][1]["workspaces"] = json!(["scribe", "orbit", "canon"]);
    let applied = shift.apply(Some(CHIEF), "trial", &version_three);
    assert!(applied.status.success(), "{applied:?}");
    let shown = shift.ok(None, &["roster", "show", "trial", "--json"], b"");
    let captain = shown["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "captain")
        .unwrap();
    assert_eq!(captain["workspaces"], json!(["orbit", "scribe", "canon"]));
    let listed = shift.ok(None, &["roster", "list", "--json"], b"");
    let trial = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|room| room["room"] == "trial")
        .unwrap();
    assert_eq!(trial["workspaces"], json!(["canon", "orbit", "scribe"]));
}

#[test]
fn house_load_and_grant_revoke_need_the_opening_chief_or_the_admiral() {
    let shift = kept_shift();
    let first = catalog("Keep scratch files in the workspace.");
    shift.ok(None, &load("chief"), &first);
    let day = shift.ok(
        None,
        &[
            "grant", "add", "--room", "trial", "--as", "chief", "--to", "captain", "--class",
            "design", "--source", "chat",
        ],
        b"",
    );
    let withheld = shift.ok(
        None,
        &[
            "grant", "withhold", "--room", "trial", "--as", "chief", "--to", "captain", "--class",
            "land", "--source", "chat",
        ],
        b"",
    );
    let list = ["grant", "list", "--room", "trial", "--json"];
    let rules = ["rule", "list", "--room", "trial", "--json"];
    let grants_before = shift.ok(None, &list, b"");
    let rules_before = shift.ok(None, &rules, b"");
    let day_id = day["id"].to_string();

    let second = catalog("Keep scratch files anywhere.");
    for seat in ["captain", "stray"] {
        shift.refused(None, &load(seat), &second, REFUSED);
        shift.refused(
            None,
            &["grant", "revoke", &day_id, "--room", "trial", "--as", seat],
            b"",
            REFUSED,
        );
    }
    assert_eq!(shift.ok(None, &list, b""), grants_before);
    assert_eq!(shift.ok(None, &rules, b""), rules_before);
    let active: Vec<_> = grants_before["grants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|grant| grant["id"].clone())
        .collect();
    assert!(active.contains(&day["id"]) && active.contains(&withheld["id"]));

    shift.ok(
        None,
        &[
            "grant", "revoke", &day_id, "--room", "trial", "--as", "chief",
        ],
        b"",
    );
    shift.ok(None, &load("chief"), &second);
    shift.admiral(&["house", "load", "--room", "trial"], &first);
    let withheld_id = withheld["id"].to_string();
    shift.admiral(&["grant", "revoke", &withheld_id, "--room", "trial"], b"");
}

#[test]
fn a_roster_replacement_needs_the_opening_chief_once_the_first_is_applied() {
    let shift = Shift::new();
    shift.join("visitor-session", "visitor", "other");
    let first = shift.apply(None, "trial", &roster());
    assert!(first.status.success(), "{first:?}");
    let before = shift.room_view("trial");

    let mut changed = roster();
    changed["seats"][1]["workspace"] = json!("docs");
    let bytes = serde_json::to_vec(&changed).unwrap();
    let apply = ["roster", "apply", "--room", "trial", "--json"];
    for session in [None, Some("visitor-session"), Some(CAPTAIN)] {
        shift.refused(session, &apply, &bytes, REFUSED);
        assert_eq!(shift.room_view("trial"), before, "{session:?}");
    }
    shift.ok(Some(CHIEF), &apply, &bytes);
    assert_ne!(shift.room_view("trial"), before);

    // The admiral on a terminal can also replace the applied roster.
    let replaced = shift.room_view("trial");
    let mut admiral_changed = changed.clone();
    admiral_changed["seats"][1]["workspace"] = json!("admiral-site");
    let admiral_bytes = serde_json::to_vec(&admiral_changed).unwrap();
    shift.admiral(&apply, &admiral_bytes);
    assert_ne!(shift.room_view("trial"), replaced);
    assert_eq!(shift.room_view("trial").0["applied_by"], "admiral");
    let text = shift.human(None, &["roster", "show", "trial"], b"");
    assert!(text.status.success(), "{text:?}");
    assert!(
        String::from_utf8(text.stdout)
            .unwrap()
            .contains(" by admiral")
    );
    // The sole chief still keeps a room after the admiral replaces its roster.
    shift.ok(Some(CHIEF), &apply, &bytes);
}

#[test]
fn terminal_admiral_is_recorded_when_first_applying_a_roster() {
    let shift = Shift::new();
    let bytes = serde_json::to_vec(&roster()).unwrap();
    let apply = ["roster", "apply", "--room", "trial", "--json"];
    shift.admiral(&apply, &bytes);
    assert_eq!(shift.room_view("trial").0["applied_by"], "admiral");
    let text = shift.human(None, &["roster", "show", "trial"], b"");
    assert!(text.status.success(), "{text:?}");
    assert!(
        String::from_utf8(text.stdout)
            .unwrap()
            .contains(" by admiral")
    );
    shift.ok(Some(CHIEF), &apply, &bytes);
}

#[test]
fn in_a_room_with_two_chiefs_only_the_one_that_applied_the_roster_replaces_it() {
    let shift = Shift::new();
    shift.join("first-session", "first", "pair");
    shift.join("second-session", "second", "pair");
    shift.join("pair-captain-session", "captain", "pair");
    let pair = json!({
        "version": 2,
        "seats": [
            {"name": "first", "role": "chief", "host": "claude-desktop"},
            {"name": "second", "role": "chief", "host": "claude-desktop"},
            {"name": "captain", "role": "captain", "host": "codex-desktop",
             "workspace": "site", "reports_to": "second"}
        ],
        "routes": []
    });
    let bytes = serde_json::to_vec(&pair).unwrap();
    let apply = ["roster", "apply", "--room", "pair", "--json"];
    shift.ok(Some("first-session"), &apply, &bytes);
    let before = shift.room_view("pair");

    shift.refused(Some("second-session"), &apply, &bytes, REFUSED);
    assert_eq!(shift.room_view("pair"), before);
    shift.ok(Some("first-session"), &apply, &bytes);
}

#[test]
fn roster_close_is_kept_by_the_opening_chief() {
    let shift = kept_shift();
    let close = ["roster", "close", "--room", "trial", "--json"];
    let status = || shift.ok(None, &["roster", "show", "trial", "--json"], b"")["status"].clone();

    let audit_count = shift.audit().len();
    shift.refused(Some(CAPTAIN), &close, b"", REFUSED);
    shift.assert_close_audit_failure(audit_count, REFUSED);
    let audit_count = shift.audit().len();
    shift.refused(None, &close, b"", "seat_required");
    shift.assert_close_audit_failure(audit_count, "seat_required");
    assert_eq!(status(), "active");

    let closed = shift.ok(Some(CHIEF), &close, b"");
    assert_eq!(closed["closed_by"], "chief");
    assert_eq!(status(), "closed");
}

/// `trial` kept by the chief's session, holding one open request from its captain.
fn shift_with_open_request() -> (Shift, String) {
    let shift = kept_shift();
    let opened = shift.ok(
        Some(CAPTAIN),
        &[
            "request",
            "--room",
            "trial",
            "--json",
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
        ],
        b"",
    );
    let id = opened["id"].as_str().unwrap().to_owned();
    (shift, id)
}

/// Join `session` to `room` as `chief` and apply the two-seat roster from it, so that session
/// is the room's opening chief.
fn keep_room(shift: &Shift, session: &str, room: &str) {
    shift.join(session, "chief", room);
    let applied = shift.apply(Some(session), room, &roster());
    assert!(applied.status.success(), "{applied:?}");
}

#[test]
fn request_carry_judges_each_room_by_the_callers_own_seat_there() {
    let (shift, id) = shift_with_open_request();

    // `next` is kept by another session under the same seat name; it holds no seat in `trial`.
    keep_room(&shift, "next-chief-session", "next");
    shift.join("next-captain-session", "captain", "next");
    // `third` is kept by the session bound to `trial`'s captain.
    keep_room(&shift, CAPTAIN, "third");
    // `elsewhere` is kept by a chief whose name `trial` does not have.
    shift.join("deputy-session", "deputy", "elsewhere");
    let elsewhere = json!({
        "version": 2,
        "seats": [{"name": "deputy", "role": "chief", "host": "claude-desktop"}],
        "routes": []
    });
    let applied = shift.apply(Some("deputy-session"), "elsewhere", &elsewhere);
    assert!(applied.status.success(), "{applied:?}");

    shift.refused(Some("next-captain-session"), &carry("next"), b"", REFUSED);
    assert_eq!(shift.requests("next"), json!([]));

    let mut denials = Vec::new();
    for (session, room) in [
        ("next-chief-session", "next"),
        (CAPTAIN, "third"),
        ("deputy-session", "elsewhere"),
    ] {
        let denied = shift.refused(Some(session), &carry(room), b"", REFUSED);
        let message = String::from_utf8(denied.stderr).unwrap();
        for detail in [
            id.as_str(),
            "Share the cache?",
            "`chief`",
            "captain",
            "stray",
        ] {
            assert!(!message.contains(detail), "{room}: {message}");
        }
        assert_eq!(shift.requests(room), json!([]), "{room}");
        denials.push(message);
    }
    assert!(
        denials.windows(2).all(|pair| pair[0] == pair[1]),
        "{denials:?}"
    );
    assert_eq!(shift.requests("trial")[0]["id"], id.as_str());
}

#[test]
fn request_carry_judges_a_session_by_its_binding_whatever_seat_the_call_names() {
    let (shift, id) = shift_with_open_request();

    // Each session keeps its own destination as `chief`, but `trial` binds it to another seat or
    // to none. Naming `chief` with `--as` must not lend it the seat it does not hold in `trial`.
    keep_room(&shift, CAPTAIN, "third");
    keep_room(&shift, STRAY, "fourth");
    keep_room(&shift, "next-chief-session", "next");

    let mut denials = Vec::new();
    for (session, room) in [
        (CAPTAIN, "third"),
        (STRAY, "fourth"),
        ("next-chief-session", "next"),
    ] {
        let args = [
            "request", "carry", "--room", room, "--from", "trial", "--as", "chief", "--json",
        ];
        let denied = shift.refused(Some(session), &args, b"", REFUSED);
        let message = String::from_utf8(denied.stderr).unwrap();
        for detail in [id.as_str(), "Share the cache?", "`chief`", "stray"] {
            assert!(!message.contains(detail), "{room}: {message}");
        }
        assert_eq!(shift.requests(room), json!([]), "{room}");
        denials.push(message);
    }
    assert!(
        denials.windows(2).all(|pair| pair[0] == pair[1]),
        "{denials:?}"
    );

    // The binding also grants: the chief session carries though the call names the captain.
    keep_room(&shift, CHIEF, "both");
    let args = [
        "request", "carry", "--room", "both", "--from", "trial", "--as", "captain", "--json",
    ];
    let carried = shift.ok(Some(CHIEF), &args, b"");
    assert_eq!(carried[0]["id"], id.as_str());
    assert_eq!(shift.requests("both")[0]["id"], id.as_str());
}

#[test]
fn request_carry_runs_for_one_session_keeping_both_rooms_or_the_admiral() {
    let (shift, id) = shift_with_open_request();

    keep_room(&shift, CHIEF, "both");
    let carried = shift.ok(Some(CHIEF), &carry("both"), b"");
    assert_eq!(carried[0]["id"], id.as_str());
    assert_eq!(shift.requests("both")[0]["id"], id.as_str());

    keep_room(&shift, "next-chief-session", "next");
    shift.admiral(&carry("next"), b"");
    assert_eq!(shift.requests("next")[0]["id"], id.as_str());
}

#[test]
fn a_terminal_admiral_opens_closing_duties_when_no_chief_keeps_the_room() {
    let shift = chiefless_shift();
    let close = ["roster", "close", "--room", "trial", "--json"];

    shift.refused(Some(CHIEF), &close, b"", REFUSED);
    let message = shift.admiral_refused(&close, b"", "closing_duties_pending");
    assert!(message.contains("captain/handoff"), "{message}");
    assert!(!message.contains("chief/"), "{message}");
    assert_eq!(room_closure(&shift), "active");
    // The refusal opened the closing phase: the captain's close phase is `open`, not `no_steps`.
    let status = trial_status(&shift);
    let captain = status["procedures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["seat"] == "captain")
        .unwrap();
    assert_eq!(captain["close"]["state"], "open", "{captain}");
}

/// `trial`'s status as the chief sees it, which lists its procedures and handoff.
fn trial_status(shift: &Shift) -> Value {
    shift.ok(
        None,
        &[
            "status", "--room", "trial", "--as", "chief", "--recent", "0", "--json",
        ],
        b"",
    )
}

/// `trial`'s lifecycle status from `roster show`.
fn room_closure(shift: &Shift) -> Value {
    shift.ok(None, &["roster", "show", "trial", "--json"], b"")["status"].clone()
}

#[test]
fn a_terminal_admiral_closes_incomplete_with_its_handoff_in_one_transaction() {
    let shift = chiefless_shift();
    let room_status = || room_closure(&shift);

    // A handoff that does not name every pending duty, or names one blank, is refused whole.
    let missing = incomplete_close("captain/other", "rerun the check");
    shift.admiral_refused(&missing, b"", "handoff_mismatch");
    let blank = incomplete_close("captain/handoff", "   ");
    shift.admiral_refused(&blank, b"", "handoff_mismatch");
    assert_eq!(room_status(), "active");
    assert_eq!(trial_status(&shift)["handoff"], Value::Null);

    // Room authority is unchanged: a chief that does not keep the room is refused with the
    // handoff too, so the admiral is the only one who can close.
    let close = incomplete_close("captain/handoff", "rerun the check");
    shift.refused(Some(CHIEF), &close, b"", REFUSED);
    shift.refused(Some(CAPTAIN), &close, b"", REFUSED);
    assert_eq!(room_status(), "active");

    let out = shift.admiral_run(&close, b"");
    assert!(out.status.success(), "{}", out.stderr);
    let closed: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(closed["closed_by"], "admiral");
    assert_eq!(closed["outcome"], "incomplete");
    assert_eq!(closed["handoff_owner"], "deputy");
    assert_eq!(closed["unresolved"], 1);
    assert_eq!(room_status(), "closed");
    let handoff = trial_status(&shift)["handoff"].clone();
    assert_eq!(handoff["owner"], "deputy", "{handoff}");
    assert_eq!(
        handoff["unresolved_items"].as_array().unwrap().len(),
        1,
        "{handoff}"
    );
}
