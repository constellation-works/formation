//! Public CLI tests for `formation roster add|list|show|update|retire`.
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
use formation_store::contract::{
    ArtifactAccess, ArtifactAttribution, ArtifactAuthorRequest, ArtifactOperationId,
    ArtifactSource, ArtifactVisibility, NewWatch, SaveArtifact,
};
use formation_store::{GroupId, HomeStore, SessionId};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const PLAN: &[u8] = include_bytes!("../../../examples/plan.json");

const DUTY: &[u8] = include_bytes!("../../../examples/duty.toml");

struct Home {
    root: TempRoot,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            root: TempRoot::new("FORMATION").unwrap(),
        };
        let dir = home.path();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(dir.join("duty.toml"), DUTY).unwrap();
        std::fs::set_permissions(
            dir.join("duty.toml"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        home
    }

    fn path(&self) -> PathBuf {
        self.root.home().join(".formation")
    }

    fn command(&self, session: Option<&str>) -> Command {
        let mut command = self.root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .env_remove("FORMATION_HOME")
            .env_remove("FORMATION_GROUP")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            command.env("CODEX_THREAD_ID", session);
        }
        command
    }

    fn run(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Output {
        let mut command = self.command(session);
        command.args(args);
        support::output_with_input(&mut command, self.root.path(), input)
    }

    fn ok(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Value {
        let out = self.run(session, args, input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        support::hook::assert_diagnostics(&out, args, session.is_some());
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn refused(&self, session: Option<&str>, args: &[&str], input: &[u8], code: &str) -> i32 {
        let out = self.run(session, args, input);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}: {error}");
        out.status.code().unwrap()
    }

    fn open(&self, group_id: &str, attempt: &str) -> Value {
        self.ok(
            None,
            &[
                "group",
                "add",
                "--attempt",
                attempt,
                "--scribe-id",
                group_id,
                "--json",
            ],
            PLAN,
        )
    }

    fn join(&self, group_id: &str, seat: &str, session: &str) -> Value {
        self.ok(
            Some(session),
            &["mail", "join", seat, "--group", group_id, "--json"],
            b"",
        )
    }

    fn assert_no_seat_folders(&self) {
        let dir = self.path();
        assert!(!dir.join("rooms").exists(), "rooms/ should not exist");
        assert!(!dir.join("sessions").exists(), "sessions/ should not exist");
        assert!(!dir.join("seats").exists(), "seats/ should not exist");
    }
}

fn seat_ids(listing: &Value) -> Vec<&str> {
    listing["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| seat["seat"].as_str().unwrap())
        .collect()
}

#[test]
fn repeated_ranks_filters_exact_lookup_offline_vs_retired_and_all_groups() {
    let home = Home::new();
    home.open("g-23", "att-23");
    home.open("g-24", "att-24");

    // Add repeated ranks (second major and second orbit sergeant) via `roster add`.
    let maj2 = home.ok(
        None,
        &[
            "roster",
            "add",
            "0-maj-research",
            "--rank",
            "major",
            "--record",
            "research",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(maj2["action"], "added");
    assert_eq!(maj2["seat"], "0-maj-research");
    assert_eq!(maj2["reports_to"], "0-colonel");
    assert_eq!(maj2["grants_authority"], false);
    assert_eq!(maj2["grants_routes"], false);

    let sgt2 = home.ok(
        None,
        &[
            "roster",
            "add",
            "orbit-sgt-2",
            "--rank",
            "sergeant",
            "--unit",
            "dashboard",
            "--workspace",
            "orbit",
            "--reports-to",
            "orbit-lt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(sgt2["unit"], "dashboard");
    assert_eq!(sgt2["workspace"], "orbit");
    assert_eq!(sgt2["reports_to"], "orbit-lt");

    // Create distinct states: online (`orbit-lt`), offline (`scribe-lt`), planned (`canon-lt`),
    // and retired (`orbit-sgt-2`).
    home.join("g-23", "orbit-lt", "sess-orbit-lt");
    // Renew presence via `mail who` so `orbit-lt` is online/held.
    let _ = home.ok(
        Some("sess-orbit-lt"),
        &["mail", "who", "--group", "g-23", "--json"],
        b"",
    );
    // Join `scribe-lt` without touching presence (or backdating seen) so it is active + offline.
    home.join("g-23", "scribe-lt", "sess-scribe-lt");
    let store = HomeStore::open(&home.path()).unwrap();
    let g23 = GroupId::try_new("g-23").unwrap();
    store
        .write_group(&g23, |tx| {
            tx.seats().touch("scribe-lt", 100)?;
            Ok(())
        })
        .unwrap();
    // Retire `orbit-sgt-2`.
    let retired = home.ok(
        None,
        &[
            "roster",
            "retire",
            "orbit-sgt-2",
            "--confirm",
            "--reason",
            "scope complete",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["seat"], "orbit-sgt-2");
    assert_eq!(retired["history_preserved"], true);

    // Filter by repeated rank (`lieutenant`, `major`, `sergeant`).
    let lts = home.ok(
        None,
        &[
            "roster",
            "list",
            "--rank",
            "lieutenant",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(
        seat_ids(&lts),
        vec!["canon-lt", "formation-lt", "orbit-lt", "scribe-lt"]
    );
    let majs = home.ok(
        None,
        &[
            "roster", "list", "--rank", "major", "--group", "g-23", "--json",
        ],
        b"",
    );
    assert_eq!(
        seat_ids(&majs),
        vec!["0-maj-architecture", "0-maj-research"]
    );

    // Filter by unit: `dashboard` selects only `orbit-sgt-2`; `orbit` selects the platoon & squads.
    let dash = home.ok(
        None,
        &[
            "roster",
            "list",
            "--unit",
            "dashboard",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(seat_ids(&dash), vec!["orbit-sgt-2"]);
    let orbit = home.ok(
        None,
        &[
            "roster", "list", "--unit", "orbit", "--group", "g-23", "--json",
        ],
        b"",
    );
    assert_eq!(
        seat_ids(&orbit),
        vec!["orbit-lt", "orbit-sgt-1", "orbit-sgt-2"]
    );

    // Default includes retired; `--active true` keeps online/offline/planned and drops retired;
    // `--active false` returns ONLY retired (never offline!).
    let all_g23 = home.ok(None, &["roster", "list", "--group", "g-23", "--json"], b"");
    assert_eq!(all_g23["seats"].as_array().unwrap().len(), 10);
    let active_only = home.ok(
        None,
        &[
            "roster", "list", "--active", "true", "--group", "g-23", "--json",
        ],
        b"",
    );
    assert_eq!(active_only["seats"].as_array().unwrap().len(), 9);
    assert!(!seat_ids(&active_only).contains(&"orbit-sgt-2"));
    let by_name = |list: &Value, name: &str| {
        list["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|seat| seat["seat"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(by_name(&active_only, "orbit-lt")["state"], "online");
    assert_eq!(by_name(&active_only, "orbit-lt")["active"], true);
    assert_eq!(by_name(&active_only, "scribe-lt")["state"], "offline");
    assert_eq!(by_name(&active_only, "scribe-lt")["active"], true);
    assert_eq!(by_name(&active_only, "canon-lt")["state"], "planned");
    assert_eq!(by_name(&active_only, "canon-lt")["active"], true);

    let retired_only = home.ok(
        None,
        &[
            "roster", "list", "--active", "false", "--group", "g-23", "--json",
        ],
        b"",
    );
    assert_eq!(seat_ids(&retired_only), vec!["orbit-sgt-2"]);
    assert_eq!(retired_only["seats"][0]["state"], "retired");
    assert_eq!(retired_only["seats"][0]["active"], false);

    // Exact ID lookup succeeds; rank lookups refuse as ambiguous.
    let exact = home.ok(
        None,
        &["roster", "show", "scribe-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(exact["seat"], "scribe-lt");
    assert_eq!(exact["active"], true);
    assert_eq!(exact["state"], "offline");

    for rank_token in ["lieutenant", "sergeant", "major", "colonel", "lt", "sgt"] {
        home.refused(
            None,
            &["roster", "show", rank_token, "--group", "g-23", "--json"],
            b"",
            "ambiguous_rank_lookup",
        );
    }
    home.refused(
        None,
        &["roster", "show", "private", "--group", "g-23", "--json"],
        b"",
        "private_no_seat",
    );
    home.refused(
        None,
        &[
            "roster",
            "retire",
            "sergeant",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "ambiguous_rank_lookup",
    );

    // `--all-groups` requires a terminal without an agent session.
    home.refused(
        None,
        &["roster", "list", "--all-groups", "--json"],
        b"",
        "terminal_required",
    );
    let mut sess_tty = home.command(Some("sess-orbit-lt"));
    sess_tty.args(["roster", "list", "--all-groups", "--json"]);
    let sess_tty_out = support::on_terminal(sess_tty);
    assert!(!sess_tty_out.status.success());
    let err: Value = serde_json::from_str(&sess_tty_out.stderr).unwrap();
    assert_eq!(err["code"], "terminal_required");

    // Default to both groups for an operator, with the old flag still accepted.
    let active_sergeants = [
        ("g-23", "formation-sgt-1"),
        ("g-23", "orbit-sgt-1"),
        ("g-24", "formation-sgt-1"),
        ("g-24", "orbit-sgt-1"),
    ];
    let mut all_sergeants = active_sergeants.to_vec();
    all_sergeants.insert(2, ("g-23", "orbit-sgt-2"));
    for (options, group, expected) in [
        (&[][..], Value::Null, all_sergeants.as_slice()),
        (&["--all-groups"][..], Value::Null, &all_sergeants),
        (&["--active", "true"][..], Value::Null, &active_sergeants),
        (
            &["--active", "false"][..],
            Value::Null,
            &[("g-23", "orbit-sgt-2")],
        ),
        (
            &["--group", "g-24"][..],
            json!("g-24"),
            &active_sergeants[2..],
        ),
    ] {
        let mut command = home.command(None);
        command
            .args(["roster", "list", "--rank", "sergeant", "--json"])
            .args(options);
        let output = support::on_terminal(command);
        assert!(output.status.success(), "{options:?}: {}", output.stderr);
        assert!(output.stderr.is_empty(), "{}", output.stderr);
        let listing: Value = serde_json::from_str(&output.stdout).unwrap();
        assert_eq!(listing["all_groups"], group.is_null());
        assert_eq!(listing["group"], group);
        let pairs: Vec<_> = listing["seats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["group"].as_str().unwrap(),
                    row["seat"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(pairs, expected, "{options:?}");
    }

    let session_listing = home.ok(Some("sess-orbit-lt"), &["roster", "list", "--json"], b"");
    assert_eq!(session_listing["all_groups"], false);
    assert_eq!(session_listing["group"], "g-23");

    // Conflicting selectors are refused before opening storage (exit 2).
    let args = [
        "roster",
        "list",
        "--all-groups",
        "--group",
        "g-23",
        "--json",
    ];
    let code = home.refused(None, &args, b"", "group_selector_conflict");
    assert_eq!(code, 2);
    home.assert_no_seat_folders();
}

#[test]
fn live_brief_prefix_budget_partial_updates_authority_and_retirement_guards() {
    let home = Home::new();
    home.open("g-23", "att-23");

    // Before filing, live brief already has one `[g-23]` prefix, live grants, rules and duties.
    let initial = home.ok(
        None,
        &["roster", "show", "orbit-sgt-1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(initial["title"], "[g-23] orbit-sgt-1: orbit-squad-1");
    assert_eq!(initial["brief"]["filed_bytes"], 0);
    assert_eq!(initial["brief"]["filed_limit_bytes"], 8192);
    let line_of = |detail: &Value, label: &str| {
        detail["brief"]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|line| line["label"] == label)
            .cloned()
    };
    assert_eq!(
        line_of(&initial, "settles").unwrap()["text"],
        "repair (orbit)"
    );

    // Title normalization keeps exactly one `[g-23]` prefix across plain, prefixed, repeated and
    // prior-group inputs.
    for (raw, expected) in [
        ("scheduler", "[g-23] orbit-sgt-1: scheduler"),
        (
            "[g-23] orbit-sgt-1: scheduler",
            "[g-23] orbit-sgt-1: scheduler",
        ),
        (
            "[g-23] [g-23] orbit-sgt-1: scheduler",
            "[g-23] orbit-sgt-1: scheduler",
        ),
        (
            "[g-19] orbit-sgt-1: transfer scope",
            "[g-23] orbit-sgt-1: transfer scope",
        ),
    ] {
        let updated = home.ok(
            None,
            &[
                "roster",
                "update",
                "orbit-sgt-1",
                "--title",
                raw,
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        );
        assert_eq!(updated["title"], expected, "raw={raw:?}");
        assert_eq!(line_of(&updated, "title").unwrap()["text"], expected);
    }

    // Partial changes preserve unrelated metadata and brief lines.
    let seeded = home.ok(
        None,
        &[
            "roster",
            "update",
            "orbit-sgt-1",
            "--model",
            "sol",
            "--effort",
            "medium",
            "--record",
            "task-100",
            "--brief-line",
            "order: watch queue",
            "--brief-line",
            "handoff: clean",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(seeded["model"], "sol");
    assert_eq!(seeded["effort"], "medium");
    assert_eq!(seeded["record"], "task-100");
    assert_eq!(seeded["unit"], "orbit-squad-1");
    assert_eq!(line_of(&seeded, "order").unwrap()["text"], "watch queue");
    assert_eq!(line_of(&seeded, "handoff").unwrap()["text"], "clean");

    let partial = home.ok(
        None,
        &[
            "roster",
            "update",
            "orbit-sgt-1",
            "--effort",
            "high",
            "--brief-stdin",
            "--group",
            "g-23",
            "--json",
        ],
        b"handoff:\norder: ship queue\n",
    );
    assert_eq!(partial["model"], "sol");
    assert_eq!(partial["effort"], "high");
    assert_eq!(partial["record"], "task-100");
    assert_eq!(partial["unit"], "orbit-squad-1");
    assert_eq!(partial["title"], "[g-23] orbit-sgt-1: transfer scope");
    assert_eq!(line_of(&partial, "order").unwrap()["text"], "ship queue");
    assert!(line_of(&partial, "handoff").is_none());
    assert_eq!(partial["removed"], json!(["handoff"]));

    // Live grants update immediately on `roster show` without re-filing the brief.
    home.join("g-23", "0-colonel", "sess-colonel");
    let _ = home.ok(
        Some("sess-colonel"),
        &[
            "grant",
            "add",
            "--to",
            "orbit-sgt-1",
            "--class",
            "ship",
            "--workspace",
            "orbit",
            "--source",
            "operator test",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let after_grant = home.ok(
        None,
        &["roster", "show", "orbit-sgt-1", "--group", "g-23", "--json"],
        b"",
    );
    let settles_text = line_of(&after_grant, "settles").unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(settles_text.contains("ship (orbit)"), "{settles_text}");
    assert!(settles_text.contains("repair (orbit)"), "{settles_text}");

    // Authority is never inferred from a seat name: a sergeant named `fake-colonel` cannot add,
    // retire, or update its superior, while its lieutenant (`orbit-lt`) can update it.
    let _ = home.ok(
        None,
        &[
            "roster",
            "add",
            "fake-colonel",
            "--rank",
            "sergeant",
            "--unit",
            "impostor",
            "--workspace",
            "orbit",
            "--reports-to",
            "orbit-lt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.join("g-23", "fake-colonel", "sess-fake-colonel");
    home.join("g-23", "orbit-lt", "sess-orbit-lt");
    home.refused(
        Some("sess-fake-colonel"),
        &[
            "roster",
            "add",
            "extra-sgt",
            "--rank",
            "sergeant",
            "--reports-to",
            "orbit-lt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "colonel_required",
    );
    home.refused(
        Some("sess-fake-colonel"),
        &[
            "roster",
            "update",
            "fake-colonel",
            "--brief-line",
            "order: self edit",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "card_writer_not_on_line",
    );
    let parent_edit = home.ok(
        Some("sess-orbit-lt"),
        &[
            "roster",
            "update",
            "fake-colonel",
            "--brief-line",
            "order: assigned by lt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(parent_edit["notified"], true);

    // Reject oversize brief writes (> 8192 bytes) and reserved labels atomically.
    let exact_bytes = 8192 - "[g-23] fake-colonel: impostor".len();
    let _ = home.ok(
        None,
        &[
            "roster",
            "update",
            "fake-colonel",
            "--title",
            "impostor",
            "--brief-stdin",
            "--group",
            "g-23",
            "--json",
        ],
        format!("order:\nnotes: {}\n", "a".repeat(exact_bytes)).as_bytes(),
    );
    let at_limit = home.ok(
        None,
        &[
            "roster",
            "show",
            "fake-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(at_limit["brief"]["filed_bytes"], 8192);
    home.refused(
        None,
        &[
            "roster",
            "update",
            "fake-colonel",
            "--brief-line",
            "extra: x",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "card_too_large",
    );
    home.refused(
        None,
        &[
            "roster",
            "update",
            "fake-colonel",
            "--brief-line",
            "settles: everything",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "card_label_reserved",
    );
    let still_at_limit = home.ok(
        None,
        &[
            "roster",
            "show",
            "fake-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(still_at_limit["brief"]["filed_bytes"], 8192);

    // Reject unconfirmed retirement.
    home.refused(
        None,
        &[
            "roster",
            "retire",
            "fake-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "confirmation_required",
    );

    // Reject occupied obligations: active direct reports, open requests, watches, reader leases.
    home.refused(
        None,
        &[
            "roster",
            "retire",
            "orbit-lt",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "seat_obligations",
    );

    // Open request held by `orbit-lt` and asked by `fake-colonel` blocks retiring `fake-colonel`.
    let opened_req = home.ok(
        Some("sess-fake-colonel"),
        &[
            "request",
            "open",
            "--class",
            "ship",
            "--workspace",
            "orbit",
            "--record",
            "rec-ob-1",
            "--ask",
            "Approve merge?",
            "--option",
            "a: yes",
            "--option",
            "b: no",
            "--recommend",
            "a",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let req_id = opened_req["id"].as_str().unwrap();
    home.refused(
        None,
        &[
            "roster",
            "retire",
            "fake-colonel",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    let _ = home.ok(
        Some("sess-orbit-lt"),
        &[
            "request", "settle", req_id, "--option", "a", "--note", "ok", "--group", "g-23",
            "--json",
        ],
        b"",
    );

    // Watch targeting `fake-colonel` blocks retirement until removed.
    let store = HomeStore::open(&home.path()).unwrap();
    let g23 = GroupId::try_new("g-23").unwrap();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    store
        .write_group(&g23, |tx| {
            let _ = tx.watch().put(&NewWatch {
                recipient: "fake-colonel",
                name: "ci",
                command: "[\"true\"]",
                cwd: "/",
                every: 60,
                added_by: "fake-colonel",
                added_at: now,
            })?;
            Ok(())
        })
        .unwrap();
    home.refused(
        None,
        &[
            "roster",
            "retire",
            "fake-colonel",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    store
        .write_group(&g23, |tx| {
            let _ = tx.watch().remove("fake-colonel", "ci")?;
            Ok(())
        })
        .unwrap();

    // Live watch reader lease on `fake-colonel` blocks retirement until stopped.
    store
        .write_group(&g23, |tx| {
            let _ = tx
                .watch_reader()
                .register("fake-colonel", 4242, now, now + 600)?;
            Ok(())
        })
        .unwrap();
    home.refused(
        None,
        &[
            "roster",
            "retire",
            "fake-colonel",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    store
        .write_group(&g23, |tx| {
            tx.watch_reader().stop(now)?;
            Ok(())
        })
        .unwrap();

    // Now all obligations are clear: retirement succeeds and reserves the ID against reuse.
    let retired = home.ok(
        None,
        &[
            "roster",
            "retire",
            "fake-colonel",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["session_released"], true);
    home.refused(
        None,
        &[
            "roster",
            "add",
            "fake-colonel",
            "--rank",
            "sergeant",
            "--reports-to",
            "orbit-lt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "seat_retired",
    );
    home.refused(
        Some("sess-reuse"),
        &["mail", "join", "fake-colonel", "--group", "g-23", "--json"],
        b"",
        "seat_retired",
    );
    home.refused(
        None,
        &[
            "roster",
            "update",
            "fake-colonel",
            "--model",
            "other",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "seat_retired",
    );
}

/// A retired seat cannot join again, so no refusal for one may offer `mail join`.
#[test]
fn a_retired_seat_named_with_as_is_told_it_is_retired_and_not_to_join() {
    let home = Home::new();
    home.open("g-23", "att-23");
    home.join("g-23", "orbit-sgt-1", "sess-sgt");
    home.ok(
        None,
        &[
            "roster",
            "retire",
            "orbit-sgt-1",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let retired = "seat `orbit-sgt-1` is retired in group `g-23` and cannot join again; \
                   retry as a joined seat eligible for this command — \
                   `formation roster list --group g-23 --active true` also lists planned seats \
                   that have not joined, so use a seat with state `online` or `offline`, \
                   not `planned`; \
                   if the eligible seat is still `planned`, have that seat join first";
    let refused = |args: &[&str], code: &str| {
        let mut args = args.to_vec();
        args.extend(["--group", "g-23", "--as", "orbit-sgt-1"]);
        // `watch check` takes its probe last, after `--`.
        if args.starts_with(&["watch", "check"]) {
            args.extend(["--", "true"]);
        }
        let out = home.run(None, &args, b"");
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let error: Value =
            serde_json::from_slice(&out.stderr).unwrap_or_else(|_| panic!("{args:?}: {out:?}"));
        assert_eq!(error, json!({ "code": code, "error": retired }), "{args:?}");
    };

    for args in [
        &["mail", "send", "0-colonel", "--id", "m-1", "--body", "hi"][..],
        &["mail", "inbox"],
        &["mail", "ack", "1"],
        &["mail", "who"],
        &["mail", "sent"],
        &["watch", "check"],
        &["watch", "resume", "probe"],
        &["request", "pass", "request-1", "--json"],
    ] {
        refused(args, "unknown_seat");
    }
    // `roster retire` keeps the roster row, which the grant refusal codes as `seat_required`.
    let grant = ["grant", "revoke", "1", "--json"];
    refused(&grant, "seat_required");

    // The seats the remedy points to leave the retired one out.
    let active = home.ok(
        None,
        &[
            "roster", "list", "--group", "g-23", "--active", "true", "--json",
        ],
        b"",
    );
    assert!(!seat_ids(&active).contains(&"orbit-sgt-1"), "{active}");

    // A retired seat that has also left the roster keeps the grant code for an unrostered one.
    let store = HomeStore::open(&home.path()).unwrap();
    store
        .write_group(&GroupId::try_new("g-23").unwrap(), |tx| {
            tx.roster().remove_seat("orbit-sgt-1")
        })
        .unwrap();
    refused(&grant, "unknown_seat");
}

/// `--active true` lists a planned colonel that has not joined, so it is not a
/// replacement for a retired seat on a request write; the retired diagnostic
/// names a joined eligible seat instead and never offers joining the retired ID.
#[test]
fn a_planned_unjoined_seat_listed_active_is_not_the_retired_seat_replacement() {
    let home = Home::new();
    home.open("g-23", "att-23");
    // A joined replacement (`orbit-lt`) and the seat that will retire; the
    // opening colonel stays planned and unjoined.
    home.join("g-23", "orbit-lt", "sess-lt");
    home.join("g-23", "orbit-sgt-1", "sess-sgt");
    home.ok(
        None,
        &[
            "roster",
            "retire",
            "orbit-sgt-1",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );

    // The active list keeps the planned colonel and drops the retired seat.
    let active = home.ok(
        None,
        &[
            "roster", "list", "--group", "g-23", "--active", "true", "--json",
        ],
        b"",
    );
    let entry = |name: &str| {
        active["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|seat| seat["seat"] == name)
            .unwrap_or_else(|| panic!("{name} missing from {active}"))
            .clone()
    };
    assert_eq!(entry("0-colonel")["active"], true, "{active}");
    assert_eq!(entry("0-colonel")["state"], "planned", "{active}");
    assert!(
        matches!(
            entry("orbit-lt")["state"].as_str(),
            Some("online" | "offline")
        ),
        "{active}"
    );
    assert!(!seat_ids(&active).contains(&"orbit-sgt-1"), "{active}");

    let refused = |seat: &str| {
        let out = home.run(
            None,
            &[
                "request",
                "pass",
                "request-1",
                "--group",
                "g-23",
                "--as",
                seat,
                "--json",
            ],
            b"",
        );
        assert_eq!(out.status.code(), Some(1), "{seat}: {out:?}");
        assert!(out.stdout.is_empty(), "{seat}: {out:?}");
        let error: Value =
            serde_json::from_slice(&out.stderr).unwrap_or_else(|_| panic!("{seat}: {out:?}"));
        (error["code"].as_str().unwrap().to_owned(), error)
    };

    // The listed planned colonel is refused as unjoined on the request write;
    // joining that (other) seat is the remedy there, not joining the retired one.
    let (code, planned) = refused("0-colonel");
    assert_eq!(code, "unknown_seat", "{planned}");
    let planned_error = planned["error"].as_str().unwrap();
    assert!(planned_error.contains("has not joined"), "{planned}");
    assert!(planned_error.contains("mail join 0-colonel"), "{planned}");

    // The retired diagnostic is actionable without the planned seat and never
    // advises joining the retired ID.
    let (code, retired) = refused("orbit-sgt-1");
    assert_eq!(code, "unknown_seat", "{retired}");
    let retired_error = retired["error"].as_str().unwrap();
    for needle in [
        "cannot join again",
        "joined seat eligible for this command",
        "`online` or `offline`",
        "not `planned`",
        "have that seat join first",
    ] {
        assert!(retired_error.contains(needle), "{retired}");
    }
    assert!(
        !retired_error.contains("mail join orbit-sgt-1"),
        "{retired}"
    );
    assert!(!retired_error.contains("mail join"), "{retired}");

    // A joined replacement passes the caller check and reaches the request
    // lookup, so its refusal is about the request, not the caller.
    let (code, joined) = refused("orbit-lt");
    assert_eq!(code, "unknown_request", "{joined}");
    assert!(
        !joined["error"].as_str().unwrap().contains("retired"),
        "{joined}"
    );
}

#[test]
fn database_only_isolation_replacement_and_artifact_attribution_preserved() {
    let home = Home::new();
    home.open("g-alpha", "att-alpha");
    home.open("g-beta", "att-beta");

    // Both groups share identical seat IDs (`orbit-sgt-1`). Give each a distinct brief.
    let _ = home.ok(
        None,
        &[
            "roster",
            "update",
            "orbit-sgt-1",
            "--title",
            "alpha work",
            "--brief-line",
            "order: alpha order",
            "--group",
            "g-alpha",
            "--json",
        ],
        b"",
    );
    let _ = home.ok(
        None,
        &[
            "roster",
            "update",
            "orbit-sgt-1",
            "--title",
            "beta work",
            "--brief-line",
            "order: beta order",
            "--group",
            "g-beta",
            "--json",
        ],
        b"",
    );
    home.assert_no_seat_folders();
    assert!(!home.path().join("groups").exists());

    // Join `orbit-sgt-1` in `g-alpha` (gen 1) and save a verified durable artifact.
    let j1 = home.join("g-alpha", "orbit-sgt-1", "sess-alpha-1");
    assert_eq!(j1["generation"], 1);
    home.assert_no_seat_folders();
    assert!(!home.path().join("groups").exists());

    let src = home.root.path().join("verification.log");
    std::fs::write(&src, b"verified pass\n").unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    let g_alpha = GroupId::try_new("g-alpha").unwrap();
    let op = ArtifactOperationId::try_new("op-alpha-1").unwrap();
    let sess1 = SessionId::try_new("sess-alpha-1").unwrap();
    let saved = store
        .save_artifact(&SaveArtifact {
            group_id: &g_alpha,
            operation_id: &op,
            source: ArtifactSource::File {
                path: &src,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess1),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: Some(2),
            at: 1_700_000_000,
        })
        .unwrap();
    let artifact_id = saved.record().artifact_id.clone();

    // Replace occupant on `orbit-sgt-1` (gen 2), then retire it (gen 3) and add replacement
    // `orbit-sgt-2` without creating any seat folder or altering artifact attribution.
    let j2 = home.join("g-alpha", "orbit-sgt-1", "sess-alpha-2");
    assert_eq!(j2["generation"], 2);
    assert_eq!(j2["replaced_session"], "sess-alpha-1");

    let retired = home.ok(
        None,
        &[
            "roster",
            "retire",
            "orbit-sgt-1",
            "--confirm",
            "--group",
            "g-alpha",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["generation"], 3);
    assert_eq!(retired["session_released"], true);

    let replacement = home.ok(
        None,
        &[
            "roster",
            "add",
            "orbit-sgt-2",
            "--rank",
            "sergeant",
            "--unit",
            "orbit-squad-2",
            "--workspace",
            "orbit",
            "--reports-to",
            "orbit-lt",
            "--title",
            "alpha successor",
            "--group",
            "g-alpha",
            "--json",
        ],
        b"",
    );
    assert_eq!(replacement["seat"], "orbit-sgt-2");
    assert_eq!(
        replacement["title"],
        "[g-alpha] orbit-sgt-2: alpha successor"
    );

    // No seat folder or `g-beta` directory was created anywhere.
    home.assert_no_seat_folders();
    assert!(!home.path().join("groups/g-alpha/seats").exists());
    assert!(!home.path().join("groups/g-beta").exists());

    // Historical seat generation history and artifact attribution remain completely intact.
    let alpha_retired = home.ok(
        None,
        &[
            "roster",
            "show",
            "orbit-sgt-1",
            "--group",
            "g-alpha",
            "--json",
        ],
        b"",
    );
    assert_eq!(alpha_retired["active"], false);
    assert_eq!(alpha_retired["state"], "retired");
    assert_eq!(alpha_retired["title"], "[g-alpha] orbit-sgt-1: alpha work");
    let events: Vec<&str> = alpha_retired["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["event"].as_str().unwrap())
        .collect();
    assert_eq!(events, vec!["join", "rebind", "retire"]);

    let verified = store
        .verify_artifact(&g_alpha, &artifact_id, ArtifactAccess::Operator)
        .unwrap();
    assert_eq!(
        verified.record.attribution,
        ArtifactAttribution::VerifiedSeat {
            seat_id: "orbit-sgt-1".to_owned(),
            occupant_generation: 1,
            session_id: Some(sess1),
        }
    );
    assert_eq!(verified.verified_byte_size, Some(14));

    // `g-beta`'s `orbit-sgt-1` remains completely isolated, active, and untouched.
    let beta_seat = home.ok(
        None,
        &[
            "roster",
            "show",
            "orbit-sgt-1",
            "--group",
            "g-beta",
            "--json",
        ],
        b"",
    );
    assert_eq!(beta_seat["active"], true);
    assert_eq!(beta_seat["state"], "planned");
    assert_eq!(beta_seat["title"], "[g-beta] orbit-sgt-1: beta work");
    let beta_order = beta_seat["brief"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["label"] == "order")
        .unwrap();
    assert_eq!(beta_order["text"], "beta order");
}

fn edited_plan(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut plan: Value = serde_json::from_slice(PLAN).unwrap();
    edit(&mut plan);
    serde_json::to_vec(&plan).unwrap()
}

#[test]
fn group_apply_preserves_roster_added_seats_and_updated_fields() {
    let home = Home::new();
    home.open("g-23", "att-23");

    // Add an out-of-plan seat via `roster add` and edit plan seats via `roster update`.
    let _ = home.ok(
        None,
        &[
            "roster",
            "add",
            "orbit-sgt-9",
            "--rank",
            "sergeant",
            "--unit",
            "dashboard",
            "--workspace",
            "orbit",
            "--reports-to",
            "orbit-lt",
            "--crew",
            "green",
            "--model",
            "m-sgt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let _ = home.ok(
        None,
        &[
            "roster",
            "update",
            "orbit-lt",
            "--crew",
            "blue",
            "--model",
            "m1",
            "--unit",
            "custom-orbit",
            "--effort",
            "high",
            "--record",
            "rec-1",
            "--workspace",
            "orbit",
            "--workspace",
            "dashboard",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let _ = home.ok(
        None,
        &[
            "roster",
            "update",
            "scribe-lt",
            "--crew",
            "red",
            "--model",
            "m2",
            "--unit",
            "custom-scribe",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );

    // Apply a provider-only change on the `orbit` platoon (diff touches `orbit-lt` and
    // `orbit-sgt-1`, while leaving `scribe-lt` unchanged and `orbit-sgt-9` outside the plan).
    let reprovided = edited_plan(|plan| {
        plan["units"][1]["provider"] = json!("claude");
    });
    let preview = home.ok(
        None,
        &["group", "apply", "g-23", "--revision", "4", "--json"],
        &reprovided,
    );
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["confirm_required"], true);
    assert_eq!(preview["changed"], json!(["orbit-lt", "orbit-sgt-1"]));
    assert_eq!(preview["removed"], json!([]));

    let applied = home.ok(
        None,
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "4",
            "--confirm",
            "--json",
        ],
        &reprovided,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 5);

    // Out-of-plan seat survives in both `roster list` and `roster show`.
    let listed = home.ok(None, &["roster", "list", "--group", "g-23", "--json"], b"");
    assert!(
        seat_ids(&listed).contains(&"orbit-sgt-9"),
        "{}",
        listed["seats"]
    );
    let sgt9 = home.ok(
        None,
        &["roster", "show", "orbit-sgt-9", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(sgt9["unit"], "dashboard");
    assert_eq!(sgt9["workspace"], "orbit");
    assert_eq!(sgt9["reports_to"], "orbit-lt");
    assert_eq!(sgt9["crew"], "green");
    assert_eq!(sgt9["model"], "m-sgt");

    // `orbit-lt` takes the new provider from the plan while keeping every unedited field.
    let orbit_lt = home.ok(
        None,
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(orbit_lt["provider"], "claude");
    assert_eq!(orbit_lt["crew"], "blue");
    assert_eq!(orbit_lt["model"], "m1");
    assert_eq!(orbit_lt["unit"], "custom-orbit");
    assert_eq!(orbit_lt["effort"], "high");
    assert_eq!(orbit_lt["record"], "rec-1");
    assert_eq!(orbit_lt["workspaces"], json!(["orbit", "dashboard"]));

    // `scribe-lt` (unchanged by the plan) keeps every edited field as well.
    let scribe_lt = home.ok(
        None,
        &["roster", "show", "scribe-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(scribe_lt["provider"], "codex");
    assert_eq!(scribe_lt["crew"], "red");
    assert_eq!(scribe_lt["model"], "m2");
    assert_eq!(scribe_lt["unit"], "custom-scribe");

    // An explicit plan change to `orbit-lt`'s `model` updates `model` while keeping `crew` and
    // the other fields the plan did not touch.
    let model_changed = edited_plan(|plan| {
        plan["units"][1]["provider"] = json!("claude");
        plan["units"][1]["model"] = json!("m-plan");
    });
    let applied_model = home.ok(
        None,
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "5",
            "--confirm",
            "--json",
        ],
        &model_changed,
    );
    assert_eq!(applied_model["applied"], true);
    assert_eq!(applied_model["revision"], 6);
    let orbit_lt_after = home.ok(
        None,
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(orbit_lt_after["model"], "m-plan");
    assert_eq!(orbit_lt_after["crew"], "blue");
    assert_eq!(orbit_lt_after["unit"], "custom-orbit");
    assert_eq!(orbit_lt_after["effort"], "high");
    assert_eq!(orbit_lt_after["record"], "rec-1");
    assert_eq!(orbit_lt_after["workspaces"], json!(["orbit", "dashboard"]));

    // Adding a seat name that already exists on the roster outside the current plan refuses
    // before any mutation and names the conflicting seat.
    let colliding = edited_plan(|plan| {
        plan["units"][1]["provider"] = json!("claude");
        plan["units"][1]["model"] = json!("m-plan");
        plan["units"].as_array_mut().unwrap().push(json!({
            "id": "orbit-squad-1",
            "kind": "squad",
            "parent": "orbit"
        }));
        plan["units"].as_array_mut().unwrap().push(json!({
            "id": "dashboard",
            "kind": "squad",
            "parent": "orbit",
            "seat": "orbit-sgt-9"
        }));
    });
    for args in [
        &["group", "apply", "g-23", "--revision", "6", "--json"][..],
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "6",
            "--confirm",
            "--json",
        ][..],
    ] {
        let out = home.run(None, args, &colliding);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "membership_lifecycle", "{args:?}: {err}");
        assert!(
            err["error"].as_str().unwrap().contains("orbit-sgt-9"),
            "{args:?}: {err}"
        );
    }
    let shown = home.ok(None, &["group", "show", "g-23", "--json"], b"");
    assert_eq!(shown["revision"], 6);
    let sgt9_after = home.ok(
        None,
        &["roster", "show", "orbit-sgt-9", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(sgt9_after["crew"], "green");
    assert_eq!(sgt9_after["model"], "m-sgt");
}

#[test]
fn group_apply_refuses_stranding_active_direct_reports() {
    let home = Home::new();
    home.open("g-24", "att-24");

    // Add an offline out-of-plan sergeant reporting to planned `orbit-lt`.
    let _ = home.ok(
        None,
        &[
            "roster",
            "add",
            "orbit-sgt-9",
            "--rank",
            "sergeant",
            "--unit",
            "orbit",
            "--workspace",
            "orbit",
            "--reports-to",
            "orbit-lt",
            "--group",
            "g-24",
            "--json",
        ],
        b"",
    );
    let drop_orbit = edited_plan(|plan| {
        plan["units"]
            .as_array_mut()
            .unwrap()
            .retain(|unit| unit["id"] != "orbit");
    });

    // Both preview and confirmation refuse to remove `orbit-lt` while offline `orbit-sgt-9`
    // actively reports to it, leaving both seats and the group revision unchanged.
    for args in [
        &["group", "apply", "g-24", "--revision", "2", "--json"][..],
        &[
            "group",
            "apply",
            "g-24",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ][..],
    ] {
        let out = home.run(None, args, &drop_orbit);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "membership_lifecycle", "{args:?}: {err}");
        let message = err["error"].as_str().unwrap();
        assert!(message.contains("orbit-lt"), "{args:?}: {err}");
        assert!(message.contains("orbit-sgt-9"), "{args:?}: {err}");
    }
    let shown = home.ok(None, &["group", "show", "g-24", "--json"], b"");
    assert_eq!(shown["revision"], 2);
    let orbit_lt = home.ok(
        None,
        &["roster", "show", "orbit-lt", "--group", "g-24", "--json"],
        b"",
    );
    assert_eq!(orbit_lt["active"], true);
    let sgt9 = home.ok(
        None,
        &["roster", "show", "orbit-sgt-9", "--group", "g-24", "--json"],
        b"",
    );
    assert_eq!(sgt9["active"], true);
    assert_eq!(sgt9["reports_to"], "orbit-lt");

    // Retiring `orbit-sgt-9` clears the active direct report; removing `orbit-lt` then still
    // protects an in-plan seat overridden via `roster update --reports-to orbit-lt`.
    let _ = home.ok(
        None,
        &[
            "roster",
            "retire",
            "orbit-sgt-9",
            "--group",
            "g-24",
            "--confirm",
            "--json",
        ],
        b"",
    );
    let _ = home.ok(
        None,
        &[
            "roster",
            "update",
            "formation-sgt-1",
            "--reports-to",
            "orbit-lt",
            "--group",
            "g-24",
            "--json",
        ],
        b"",
    );
    for args in [
        &["group", "apply", "g-24", "--revision", "4", "--json"][..],
        &[
            "group",
            "apply",
            "g-24",
            "--revision",
            "4",
            "--confirm",
            "--json",
        ][..],
    ] {
        let out = home.run(None, args, &drop_orbit);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "membership_lifecycle", "{args:?}: {err}");
        let message = err["error"].as_str().unwrap();
        assert!(message.contains("orbit-lt"), "{args:?}: {err}");
        assert!(message.contains("formation-sgt-1"), "{args:?}: {err}");
    }
    let shown_after = home.ok(None, &["group", "show", "g-24", "--json"], b"");
    assert_eq!(shown_after["revision"], 4);
    let form_sgt_before = home.ok(
        None,
        &[
            "roster",
            "show",
            "formation-sgt-1",
            "--group",
            "g-24",
            "--json",
        ],
        b"",
    );
    assert_eq!(form_sgt_before["reports_to"], "orbit-lt");
    let orbit_lt_still = home.ok(
        None,
        &["roster", "show", "orbit-lt", "--group", "g-24", "--json"],
        b"",
    );
    assert_eq!(orbit_lt_still["active"], true);

    // Retiring `canon-lt` makes it an invalid reporting target for a plan change.
    let _ = home.ok(
        None,
        &[
            "roster",
            "retire",
            "canon-lt",
            "--group",
            "g-24",
            "--confirm",
            "--json",
        ],
        b"",
    );
    let reparent_to_retired = edited_plan(|plan| {
        plan["units"]
            .as_array_mut()
            .unwrap()
            .retain(|unit| unit["id"] != "orbit");
        // Keep the deployed mode while moving the original sergeant.
        plan["units"].as_array_mut().unwrap().push(json!({
            "id":"formation-cover", "kind":"squad",
            "parent":"formation", "seat":"formation-sgt-2"
        }));
        plan["units"].as_array_mut().unwrap().push(json!({
            "id": "formation-squad-1",
            "kind": "squad",
            "parent": "canon",
            "seat": "formation-sgt-1"
        }));
    });
    for args in [
        &["group", "apply", "g-24", "--revision", "5", "--json"][..],
        &[
            "group",
            "apply",
            "g-24",
            "--revision",
            "5",
            "--confirm",
            "--json",
        ][..],
    ] {
        let out = home.run(None, args, &reparent_to_retired);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "membership_lifecycle", "{args:?}: {err}");
        let message = err["error"].as_str().unwrap();
        assert!(message.contains("formation-sgt-1"), "{args:?}: {err}");
        assert!(message.contains("canon-lt"), "{args:?}: {err}");
    }
    let shown_retired = home.ok(None, &["group", "show", "g-24", "--json"], b"");
    assert_eq!(shown_retired["revision"], 5);

    // Supplying a valid reporting change to active `scribe-lt` allows the apply to remove
    // `orbit-lt` while preserving the retired `orbit-sgt-9` and reparenting `formation-sgt-1`.
    let reparent_to_scribe = edited_plan(|plan| {
        plan["units"]
            .as_array_mut()
            .unwrap()
            .retain(|unit| unit["id"] != "orbit");
        // Keep the deployed mode while moving the original sergeant.
        plan["units"].as_array_mut().unwrap().push(json!({
            "id":"formation-cover", "kind":"squad",
            "parent":"formation", "seat":"formation-sgt-2"
        }));
        plan["units"].as_array_mut().unwrap().push(json!({
            "id": "formation-squad-1",
            "kind": "squad",
            "parent": "scribe",
            "seat": "formation-sgt-1"
        }));
    });
    let preview = home.ok(
        None,
        &["group", "apply", "g-24", "--revision", "5", "--json"],
        &reparent_to_scribe,
    );
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["confirm_required"], true);
    assert_eq!(preview["removed"], json!(["orbit-lt", "orbit-sgt-1"]));
    let applied = home.ok(
        None,
        &[
            "group",
            "apply",
            "g-24",
            "--revision",
            "5",
            "--confirm",
            "--json",
        ],
        &reparent_to_scribe,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 6);
    let form_sgt_after = home.ok(
        None,
        &[
            "roster",
            "show",
            "formation-sgt-1",
            "--group",
            "g-24",
            "--json",
        ],
        b"",
    );
    assert_eq!(form_sgt_after["reports_to"], "scribe-lt");
    let listed = home.ok(None, &["roster", "list", "--group", "g-24", "--json"], b"");
    assert!(
        !seat_ids(&listed).contains(&"orbit-lt"),
        "{}",
        listed["seats"]
    );
    let sgt9_after = home.ok(
        None,
        &["roster", "show", "orbit-sgt-9", "--group", "g-24", "--json"],
        b"",
    );
    assert_eq!(sgt9_after["active"], false);
    assert_eq!(sgt9_after["reports_to"], "orbit-lt");
}

/// Text a seat wrote cannot reorder or break a line of human output.
#[test]
fn lists_and_retirement_escape_direction_marks_and_separators() {
    let home = Home::new();
    home.open("g-23", "open-first");
    let title = "dash\u{202e}board\u{2028}work";
    let _ = home.ok(
        None,
        &[
            "roster",
            "update",
            "orbit-sgt-1",
            "--title",
            title,
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let human = |args: &[&str]| {
        let mut command = home.command(None);
        command.args(args).env("FORMATION_FORMAT", "human");
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{args:?}: {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!text.contains(['\u{202e}', '\u{2028}']), "{args:?}: {text}");
        text
    };
    let shown = r"dash\u{202e}board\u{2028}work";
    for args in [
        &["roster", "list", "--group", "g-23"][..],
        &["roster", "show", "orbit-sgt-1", "--group", "g-23"],
    ] {
        let text = human(args);
        assert!(text.contains(shown), "{args:?}: {text}");
    }
    // Only the operator's terminal lists the seats of every group.
    let mut every = home.command(None);
    every.args(["roster", "list", "--all-groups"]);
    let every = support::on_terminal_sized(every, 200);
    assert!(every.status.success(), "{}", every.stderr);
    assert!(every.stdout.contains(shown), "{}", every.stdout);
    assert!(
        !every.stdout.contains(['\u{202e}', '\u{2028}']),
        "{}",
        every.stdout
    );
    let retired = human(&[
        "roster",
        "retire",
        "orbit-sgt-1",
        "--confirm",
        "--reason",
        title,
        "--group",
        "g-23",
    ]);
    assert!(retired.contains(shown), "{retired}");
}

#[test]
fn roster_show_duty_hint_runs_for_leading_hyphen_ids() {
    let home = Home::new();
    let write_duty = |bytes: &[u8]| {
        let path = home.path().join("duty.toml");
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        home.ok(None, &["duty", "check", "--json"], b"")["digest"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let open_from_plan = |group_id: &str, attempt: &str| {
        let plan = edited_plan(|plan| {
            plan["group"] = json!(group_id);
        });
        let _ = home.ok(
            None,
            &["group", "add", "--attempt", attempt, "--json"],
            &plan,
        );
    };
    let add_seat = |group_id: &str, seat: &str| {
        let group_flag = format!("--group={group_id}");
        let _ = home.ok(
            None,
            &[
                "roster",
                "add",
                "--rank",
                "sergeant",
                "--reports-to",
                "orbit-lt",
                &group_flag,
                "--json",
                "--",
                seat,
            ],
            b"",
        );
    };

    let g23_digest = home.ok(None, &["duty", "check", "--json"], b"")["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    home.open("g-23", "att-23");
    add_seat("g-23", "-reviewer");

    let shift_marker = "shift-only pinned check";
    let shift_duty = format!(
        "[duty.global]\nstarting = \"Shift start.\"\n\n[duty.sergeant]\nduring = \"{shift_marker}\"\n"
    );
    let shift_digest = write_duty(shift_duty.as_bytes());
    open_from_plan("-shift", "att-shift");
    add_seat("-shift", "-reviewer");
    add_seat("-shift", "--help");

    let flag_marker = "group-flag pinned check";
    let flag_duty = format!(
        "[duty.global]\nstarting = \"Flag group start.\"\n\n[duty.sergeant]\nduring = \"{flag_marker}\"\n"
    );
    let flag_digest = write_duty(flag_duty.as_bytes());
    open_from_plan("--group", "att-flag");
    add_seat("--group", "--assigned");
    add_seat("--group", "--group");

    // Overwrite live duty.toml so any fallback to live state fails immediately.
    let live_decoy = "live-only decoy";
    let _ = write_duty(format!("[duty.global]\nstarting = \"{live_decoy}\"\n").as_bytes());

    let cases = [
        (
            "g-23",
            "orbit-sgt-1",
            g23_digest.as_str(),
            "Keep evidence with the work.",
        ),
        (
            "g-23",
            "-reviewer",
            g23_digest.as_str(),
            "Keep evidence with the work.",
        ),
        ("-shift", "orbit-sgt-1", shift_digest.as_str(), shift_marker),
        ("-shift", "-reviewer", shift_digest.as_str(), shift_marker),
        ("-shift", "--help", shift_digest.as_str(), shift_marker),
        ("--group", "--assigned", flag_digest.as_str(), flag_marker),
        ("--group", "--group", flag_digest.as_str(), flag_marker),
    ];

    for (group_id, seat, expected_digest, expected_marker) in cases {
        let group_flag = format!("--group={group_id}");
        let detail = home.ok(
            None,
            &["roster", "show", &group_flag, "--json", "--", seat],
            b"",
        );
        let command = detail["duty"]["command"].as_str().unwrap();
        let digest = detail["duty"]["digest"].as_str().unwrap();
        assert_eq!(digest, expected_digest, "{group_id}/{seat}");
        if group_id == "g-23" && seat == "orbit-sgt-1" {
            assert_eq!(
                command,
                "formation duty show orbit-sgt-1 --assigned --group g-23"
            );
        }
        let expected_brief = format!("`{command}` (pinned {expected_digest})");
        let duties_line = detail["brief"]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|line| line["label"] == "duties")
            .unwrap();
        assert_eq!(duties_line["text"], expected_brief, "{group_id}/{seat}");
        assert!(
            detail["brief"]["text"]
                .as_str()
                .unwrap()
                .contains(&expected_brief),
            "{group_id}/{seat}: {}",
            detail["brief"]["text"]
        );

        let tokens: Vec<&str> = command.split_ascii_whitespace().collect();
        assert_eq!(tokens.first().copied(), Some("formation"), "{command}");
        let out = home.run(None, &tokens[1..], b"");
        assert!(
            out.status.success(),
            "{group_id}/{seat} `{command}` failed: {out:?}"
        );
        assert!(out.stderr.is_empty(), "{group_id}/{seat}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        let header = stdout.lines().next().unwrap_or_default();
        assert_eq!(
            header,
            format!("{group_id} {seat} (sergeant) generation unbound {expected_digest}"),
            "{group_id}/{seat} `{command}`: {stdout}"
        );
        assert!(
            stdout.contains(expected_marker),
            "{group_id}/{seat} `{command}` missing {expected_marker:?}: {stdout}"
        );
        assert!(
            !stdout.contains(live_decoy),
            "{group_id}/{seat} `{command}` read live duty.toml: {stdout}"
        );
    }
}

#[test]
fn opening_and_first_turn_examples_run_for_leading_hyphen_ids() {
    const START: &str = include_str!("../../../plugin/skills/formation/references/start.md");
    const SEAT: &str = include_str!("../../../plugin/skills/formation/references/seat.md");
    // Differs from the duty text, which the opening colonel reads before the load.
    const RULE: &str = "Record why before restarting a drain.";
    let home = Home::new();
    let plan = edited_plan(|plan| {
        plan["group"] = json!("-shift");
        plan["units"][0]["seat"] = json!("-colonel");
    });
    let _ = home.ok(
        None,
        &["group", "add", "--attempt", "att-rule", "--json"],
        &plan,
    );
    let _ = home.ok(
        None,
        &[
            "roster",
            "add",
            "--rank",
            "sergeant",
            "--reports-to",
            "orbit-lt",
            "--group=-shift",
            "--json",
            "--",
            "-reviewer",
        ],
        b"",
    );

    let examples = |doc: &str, prefix: &str, seat: &str| -> Vec<String> {
        doc.lines()
            .filter_map(|line| {
                let rest = &line[line.find(prefix)?..];
                Some(rest[..rest.find('`').unwrap_or(rest.len())].trim_end())
            })
            .map(|line| {
                line.replace("<your seat>", seat)
                    .replace("<seat>", seat)
                    .replace("<group>", "-shift")
            })
            .collect()
    };
    let run = |session: Option<&str>, command: &str, input: &[u8]| -> String {
        let tokens: Vec<&str> = command.split_ascii_whitespace().collect();
        assert_eq!(tokens.first().copied(), Some("formation"), "{command}");
        let out = home.run(session, &tokens[1..], input);
        assert!(out.status.success(), "`{command}` failed: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let joins = examples(START, "formation mail join ", "-colonel");
    assert_eq!(joins.len(), 1);
    run(Some("sess-colonel"), &joins[0], b"");
    let joins = examples(SEAT, "formation mail join ", "-reviewer");
    assert_eq!(joins.len(), 1);
    run(Some("sess-reviewer"), &joins[0], b"");

    let opening_rules = examples(START, "formation rule list ", "-colonel");
    let seat_rules = examples(SEAT, "formation rule list ", "-reviewer");
    assert_eq!(opening_rules.len(), 2);
    assert_eq!(seat_rules.len(), 1);
    run(Some("sess-reviewer"), &seat_rules[0], b"");

    // The opening colonel reads from its joined session (STD-04 §R1). Before the load, that
    // is `roster show`, the duties command it prints, then the first rule list, which prints
    // nothing on stdout while no rule binds the seat.
    let colonel = |command: &str| run(Some("sess-colonel"), command, b"");
    let shows = examples(START, "formation roster show ", "-colonel");
    assert_eq!(shows.len(), 1);
    let shown = colonel(&shows[0]);
    let duties = shown
        .lines()
        .find_map(|line| line.strip_prefix("duties:"))
        .and_then(|rest| rest.split('`').nth(1))
        .unwrap();
    let read = colonel(duties);
    let listed = colonel(&opening_rules[0]);
    let before = format!("{shown}{read}{listed}");
    assert!(before.contains("-shift -colonel (colonel)"), "{before}");
    assert!(!before.contains(RULE), "{before}");

    let catalog = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Starting and restarting drains"}],
        "rules": [{
            "id": "drain-reason", "to": ["colonel", "sergeant"], "about": ["drain"],
            "rule": RULE, "source": "chat 2026-12-07"
        }]
    });
    let loads = examples(START, "formation house load ", "-colonel");
    assert_eq!(loads.len(), 1);
    let command = loads[0].split(" < ").next().unwrap();
    run(
        Some("sess-colonel"),
        command,
        &serde_json::to_vec(&catalog).unwrap(),
    );
    let after = colonel(&opening_rules[1]);
    assert!(after.contains(RULE), "{after}");
    assert!(run(Some("sess-reviewer"), &seat_rules[0], b"").contains(RULE));

    let detail = home.ok(
        Some("sess-reviewer"),
        &[
            "roster",
            "show",
            "--group=-shift",
            "--json",
            "--",
            "-reviewer",
        ],
        b"",
    );
    let line = detail["brief"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["label"] == "rules")
        .unwrap()["text"]
        .as_str()
        .unwrap();
    let command = line.strip_prefix('`').unwrap().split('`').next().unwrap();
    assert!(run(Some("sess-reviewer"), command, b"").contains(RULE));
}
