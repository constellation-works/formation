//! Group authority: the opening colonel or the general loads, revokes and carries.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[allow(dead_code, reason = "this crate uses the stdin and terminal helpers")]
mod support;

use serde_json::{Value, json};

use support::general::{COLONEL, Home, LIEUTENANT, OPEN_REQUEST};
use support::staffed;

const REFUSED: &str = "opening_colonel_required";

fn catalog(rule: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": 2,
        "subjects": [{"name": "files", "covers": "Where scratch files live"}],
        "grants": [{"effect": "withhold", "to": "lieutenant", "class": "direction",
                    "workspace": "site", "source": "house file"}],
        "rules": [{"id": "scratch", "to": "all", "about": ["files"], "rule": rule,
                   "source": "house file"}]
    }))
    .unwrap()
}

/// `trial` with its roster applied and a joined seat that is off the roster.
fn staffed_home() -> Home {
    let home = Home::new();
    home.apply_roster("trial");
    staffed::join(&home.dir(), "trial", "stray", Some("stray-session"));
    home
}

fn run(home: &Home, session: Option<&str>, args: &[&str], input: &[u8]) -> Result<Value, String> {
    let mut command = home.command(session);
    command.args(args);
    let out = support::output_with_input(&mut command, &home.dir(), input);
    if out.status.success() {
        return Ok(serde_json::from_slice(&out.stdout).unwrap());
    }
    assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    Err(support::general::code(&out.stderr))
}

fn general(home: &Home, args: &[&str], input: &[u8]) {
    let mut command = home.command(None);
    command.args(args);
    let out = support::on_terminal_with_input(command, &home.dir(), input);
    assert!(out.status.success(), "{args:?}: {}", out.stderr);
}

#[test]
fn house_load_and_grant_revoke_need_the_opening_colonel_or_the_general() {
    let home = staffed_home();
    let load = ["house", "load", "--group", "trial"];
    let first = catalog("Keep scratch files in the workspace.");
    run(&home, Some(COLONEL), &load, &first).unwrap();
    let grant = |verb: &str, class: &str| {
        let args = [
            "grant",
            verb,
            "--group",
            "trial",
            "--to",
            "lieutenant",
            "--class",
            class,
            "--source",
            "chat",
        ];
        run(&home, Some(COLONEL), &args, b"").unwrap()["id"].to_string()
    };
    let (day, withheld) = (grant("add", "design"), grant("withhold", "land"));
    let revoke = |id: &'static str| ["grant", "revoke", id, "--group", "trial"];
    let (day, withheld): (&'static str, &'static str) = (day.leak(), withheld.leak());
    let state = || {
        [["grant", "list"], ["rule", "list"]].map(|list| {
            let args = [list[0], list[1], "--group", "trial", "--json"];
            run(&home, None, &args, b"").unwrap()
        })
    };
    let before = state();

    let second = catalog("Keep scratch files anywhere.");
    for session in [LIEUTENANT, "stray-session"] {
        for (args, input) in [(&load[..], &second[..]), (&revoke(day), b"")] {
            assert_eq!(run(&home, Some(session), args, input), Err(REFUSED.into()));
        }
    }
    assert_eq!(state(), before);

    run(&home, Some(COLONEL), &revoke(day), b"").unwrap();
    run(&home, Some(COLONEL), &load, &second).unwrap();
    general(&home, &load, &first);
    general(&home, &revoke(withheld), b"");
}

#[test]
fn request_carry_needs_a_keeper_of_both_groups_and_says_nothing_about_the_source() {
    let home = staffed_home();
    let id = home.request_ok(LIEUTENANT, OPEN_REQUEST)["id"].clone();
    // `next` has its own colonel, under the same seat name, who holds no seat in `trial`.
    for (session, seat) in [
        ("next-colonel", "colonel"),
        ("next-lieutenant", "lieutenant"),
    ] {
        staffed::join(&home.dir(), "next", seat, Some(session));
    }
    home.apply_roster("next");
    let carry = [
        "request", "carry", "--group", "next", "--from", "trial", "--json",
    ];
    let list = ["request", "list", "--group", "next", "--json"];

    for session in ["next-colonel", "next-lieutenant", COLONEL, "stray-session"] {
        let mut command = home.command(Some(session));
        command.args(carry);
        let out = support::output_with_input(&mut command, &home.dir(), b"");
        assert_eq!(out.status.code(), Some(1), "{session}: {out:?}");
        let message = String::from_utf8(out.stderr).unwrap();
        for detail in [id.as_str().unwrap(), "Share the cache?", "stray"] {
            assert!(!message.contains(detail), "{session}: {message}");
        }
        assert_eq!(run(&home, None, &list, b""), Ok(json!([])), "{session}");
    }

    general(&home, &carry, b"");
    assert_eq!(run(&home, None, &list, b"").unwrap()[0]["id"], id);
}
