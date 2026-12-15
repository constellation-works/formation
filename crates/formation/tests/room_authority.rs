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

    /// Run `args` as the admiral: a terminal call with no session and no seat named.
    fn admiral(&self, args: &[&str], input: &[u8]) {
        let mut cmd = self.command(None);
        cmd.args(args);
        let out = support::on_terminal_with_input(cmd, self.0.path(), input);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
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

/// `trial` with its roster applied from the chief's session, so the chief keeps the room.
fn kept_shift() -> Shift {
    let shift = Shift::new();
    let out = shift.apply(Some(CHIEF), "trial", &roster());
    assert!(out.status.success(), "{out:?}");
    shift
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

    shift.refused(Some(CAPTAIN), &close, b"", REFUSED);
    shift.refused(None, &close, b"", "seat_required");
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
