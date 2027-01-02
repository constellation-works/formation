//! Opening, staffing, applying plans and suspending a group.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[path = "support/evidence.rs"]
mod evidence;
#[path = "support/group.rs"]
mod group;
#[path = "support/legacy_room.rs"]
mod legacy_room;
#[allow(dead_code, reason = "this crate uses the stdin helper")]
mod support;

use cw_testkit::TempRoot;
use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactOperationId, ArtifactSource, ArtifactVisibility,
    GroupChangeKind, GroupPlanRecord, SaveArtifact, SeatStartState,
};
use formation_store::{GroupId, HomeStore, SessionId};
use serde_json::{Value, json};
use std::path::Path;

use group::{
    DUTY, Home, LIEUTENANT, PLAN, edited, history_kinds, seat_json, stored_start, stored_starts,
};

/// The example plan with a second, explicitly declared squad in the orbit platoon.
fn reinforced() -> Vec<u8> {
    let mut plan: Value = serde_json::from_slice(PLAN).unwrap();
    let units = plan["units"].as_array_mut().unwrap();
    units.push(json!({"id": "orbit-squad-1", "kind": "squad", "parent": "orbit"}));
    units.push(json!({"id": "dashboard", "kind": "squad", "parent": "orbit"}));
    serde_json::to_vec(&plan).unwrap()
}

fn seat_names(staffing: &Value) -> Vec<&str> {
    staffing["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| seat["name"].as_str().unwrap())
        .collect()
}

#[test]
fn replayed_opening_after_an_injected_interruption_finds_one_group_and_every_planned_seat() {
    let home = Home::new();
    let skill = include_str!("../../../plugin/skills/formation/references/start.md");
    let plan = skill
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("\n```")
        .unwrap()
        .0
        .as_bytes();
    let checked = home.ok(&["group", "check", "--json"], plan);
    assert_eq!(checked["human_general"], 1);
    assert_eq!(checked["agent_seats"], 5);
    assert_eq!(checked["rank_counts"]["major"], 1);
    assert_eq!(checked["unit_counts"]["company"], Value::Null);
    assert_eq!(checked["routes_granted"], false);
    let staffed = checked["seats"].as_array().unwrap();
    assert!(staffed.iter().all(|seat| seat["provider"].is_string()
        && seat["model"].is_string()
        && seat["effort"].is_string()));
    for (name, provider, model) in [
        ("orbit-sgt-1", "codex", "terra"),
        ("scribe-lt", "claude", "sonnet"),
    ] {
        let seat = staffed.iter().find(|seat| seat["name"] == name).unwrap();
        assert_eq!(seat["provider"], provider);
        assert_eq!(seat["model"], model);
        assert_eq!(seat["effort"], "medium");
    }
    HomeStore::create(&home.path())
        .unwrap()
        .write(|_| Ok(()))
        .unwrap();
    // Interrupt the opening transaction after the group, attempt, duties and most starts.
    home.sql(
        "CREATE TRIGGER inject_interruption BEFORE INSERT ON group_seat_start
         WHEN NEW.seat = 'scribe-lt'
         BEGIN SELECT RAISE(ABORT, 'injected interruption'); END;",
    );
    let args = ["group", "add", "--attempt", "sample-opening", "--json"];
    let out = home.run(&args, plan);
    assert!(!out.status.success(), "{out:?}");
    assert!(home.groups().is_empty());
    home.sql("DROP TRIGGER inject_interruption;");

    let created = home.ok(&args, plan);
    assert_eq!(created["outcome"], "created");
    let id = created["group"].as_str().unwrap().to_owned();
    assert!(id.starts_with("local-"), "{id}");
    assert_eq!(created["id_origin"], "local");
    for replay in [home.ok(&args, plan), home.ok(&args, plan)] {
        assert_eq!(replay["outcome"], "resumed");
        assert_eq!(replay["group"], id.as_str());
        assert_eq!(replay["revision"], 1);
        assert_eq!(replay["agent_seats"], 5);
        assert_eq!(replay["pending_starts"], 5);
        assert_eq!(replay["battalion"], "hq");
        assert_eq!(replay["colonel"], "0-colonel");
        assert_eq!(replay["grants_routes"], false);
        assert_eq!(seat_names(&replay), seat_names(&created));
    }
    let groups = home.groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["seats"]["planned"], 5);
    let shown = home.show(&id);
    assert_eq!(shown["revision"], 1);
    assert_eq!(shown["seats"].as_array().unwrap().len(), 5);
    home.assert_only_the_database();
}

#[test]
fn conflicting_ids_invalid_plans_and_stale_revisions_commit_nothing() {
    let home = Home::new();
    // Offline validation opens no home and grants no routes.
    let offline = Home {
        root: TempRoot::new("FORMATION").unwrap(),
    };
    let checked = offline.ok(&["group", "check", "--json"], PLAN);
    assert_eq!(checked["agent_seats"], 8);
    assert_eq!(checked["routes_granted"], false);
    assert!(!offline.path().exists());

    let opened = home.open("opening-1", PLAN);
    assert_eq!(opened["group"], "g-23");
    assert_eq!(opened["id_origin"], "scribe");

    let refusals: [(&[&str], Vec<u8>, &str, i32); 9] = [
        (
            &[
                "group",
                "add",
                "--attempt",
                "opening-1",
                "--scribe-id",
                "g-24",
            ],
            PLAN.to_vec(),
            "group_identity_conflict",
            1,
        ),
        (
            &[
                "group",
                "add",
                "--attempt",
                "opening-1",
                "--scribe-id",
                "g-23",
            ],
            reinforced(),
            "group_plan_conflict",
            1,
        ),
        (
            &[
                "group",
                "add",
                "--attempt",
                "opening-2",
                "--scribe-id",
                "g-23",
            ],
            PLAN.to_vec(),
            "group_identity_conflict",
            1,
        ),
        (
            &["group", "add", "--attempt", "opening-3"],
            edited(|plan| plan["units"][4]["repo"] = json!("orbit")),
            "duplicate_repo",
            1,
        ),
        (
            &["group", "add", "--attempt", "opening-3"],
            edited(|plan| {
                plan["units"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": "hq-2", "kind": "battalion"}));
            }),
            "invalid_plan",
            1,
        ),
        (
            &["group", "apply", "g-23", "--revision", "0", "--confirm"],
            reinforced(),
            "stale_group_revision",
            1,
        ),
        (
            &["group", "apply", "g-23", "--revision", "2"],
            reinforced(),
            "stale_group_revision",
            1,
        ),
        (
            &["group", "update", "g-23", "--revision", "4", "--suspend"],
            Vec::new(),
            "stale_group_revision",
            1,
        ),
        (
            &["group", "check"],
            vec![b' '; 256 * 1024 + 1],
            "roster_input",
            1,
        ),
    ];
    for (args, input, code, exit) in &refusals {
        let mut args = args.to_vec();
        args.push("--json");
        assert_eq!(home.refused(&args, input, code), *exit, "{args:?}");
    }

    let groups = home.groups();
    assert_eq!(groups.len(), 1, "{groups:?}");
    let shown = home.show("g-23");
    assert_eq!(shown["revision"], 1);
    assert_eq!(shown["status"], "active");
    assert_eq!(shown["seats"].as_array().unwrap().len(), 8);
    assert_eq!(history_kinds(&home.path()), [GroupChangeKind::Open]);
}

#[test]
fn bulk_apply_previews_and_suspension_keeps_claims_while_blocking_assignments() {
    let home = Home::new();
    home.open("opening-1", PLAN);
    home.join("orbit-lt", LIEUTENANT);

    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &reinforced(),
    );
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["confirm_required"], true);
    assert_eq!(preview["added"], json!(["orbit-sgt-2"]));
    assert_eq!(preview["unchanged"], 8);
    assert_eq!(home.show("g-23")["revision"], 1);
    assert_eq!(home.show("g-23")["seats"].as_array().unwrap().len(), 8);

    let reason = r#"host isn't up at "work\stage""#;
    let suspended = home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--suspend",
            "--reason",
            reason,
            "--json",
        ],
        b"",
    );
    assert_eq!(suspended["status"], "suspended");
    assert_eq!(suspended["revision"], 2);
    assert_eq!(suspended["joined_seats"], 1);
    assert_eq!(suspended["suspended_reason"], reason);
    let held = home.show("g-23");
    for confirm in [false, true] {
        let mut args = vec!["group", "apply", "g-23", "--revision", "2", "--json"];
        if confirm {
            args.push("--confirm");
        }
        home.refused(&args, &reinforced(), "group_state");
        assert_eq!(home.show("g-23"), held);
    }
    let lieutenant = held["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "orbit-lt")
        .unwrap();
    assert_eq!(lieutenant["generation"], 1);
    assert_eq!(held["status"], "suspended");
    home.assert_only_the_database();

    let resumed = home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "2",
            "--resume",
            "--json",
        ],
        b"",
    );
    assert_eq!(resumed["status"], "active");
    assert_eq!(resumed["joined_seats"], 1);
    home.assert_only_the_database();

    // A seat changes the group only as the colonel.
    home.refused_as(
        Some(LIEUTENANT),
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "3",
            "--confirm",
            "--json",
        ],
        &reinforced(),
        "colonel_required",
    );
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "3",
            "--confirm",
            "--json",
        ],
        &reinforced(),
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 4);
    assert_eq!(applied["agent_seats"], 9);
    let starts: Vec<(&str, &str)> = applied["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| {
            (
                seat["name"].as_str().unwrap(),
                seat["start"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(starts.contains(&("orbit-lt", "joined")), "{starts:?}");
    assert!(starts.contains(&("orbit-sgt-2", "planned")), "{starts:?}");

    // Membership changes go through the roster lifecycle, never a plan.
    let refused_plans = [
        edited(|plan| {
            plan["units"].as_array_mut().unwrap().remove(1);
        }),
        edited(|plan| {
            for unit in plan["units"].as_array_mut().unwrap() {
                if unit["kind"] == "battalion" {
                    unit["id"] = json!("hq-2");
                } else {
                    unit["parent"] = json!("hq-2");
                }
            }
        }),
        edited(|plan| plan["units"][0]["seat"] = json!("1-colonel")),
    ];
    for plan in &refused_plans {
        home.refused(
            &[
                "group",
                "apply",
                "g-23",
                "--revision",
                "4",
                "--confirm",
                "--json",
            ],
            plan,
            "membership_lifecycle",
        );
    }
    assert_eq!(
        history_kinds(&home.path()),
        [
            GroupChangeKind::Open,
            GroupChangeKind::Suspend,
            GroupChangeKind::Resume,
            GroupChangeKind::Apply,
        ]
    );
}

/// Every mutating `group apply` and `group update` shape, as arguments plus stdin.
fn group_changes(revision: &str) -> Vec<(Vec<&str>, Vec<u8>)> {
    let apply = |confirm: bool| {
        let mut args = vec!["group", "apply", "g-23", "--revision", revision];
        if confirm {
            args.push("--confirm");
        }
        args.push("--json");
        (args, reinforced())
    };
    let update = |flag: &[&'static str]| {
        let mut args = vec!["group", "update", "g-23", "--revision", revision];
        args.extend_from_slice(flag);
        args.push("--json");
        (args, Vec::new())
    };
    vec![
        apply(false),
        apply(true),
        update(&["--title", "nightly"]),
        update(&["--clear-title"]),
        update(&["--suspend"]),
        update(&["--resume"]),
    ]
}

#[test]
fn unbound_retired_and_stale_sessions_cannot_change_a_group_as_the_general() {
    let home = Home::new();
    home.open("opening-1", PLAN);
    home.join("orbit-lt", LIEUTENANT);
    home.join("orbit-sgt", "orbit-sgt-session");

    let refuse_all = |session: &str, revision: &str| {
        for (args, input) in group_changes(revision) {
            home.refused_as(Some(session), &args, &input, "unauthorized_session");
        }
    };

    // A session that never joined.
    refuse_all("never-joined-session", "1");

    // A session superseded by a newer join of the same seat.
    home.join("orbit-lt", "orbit-lt-session-2");
    refuse_all(LIEUTENANT, "1");

    // A session whose seat was retired.
    let group = GroupId::try_new("g-23").unwrap();
    HomeStore::open(&home.path())
        .unwrap()
        .write_group(&group, |tx| {
            tx.seats().retire("orbit-sgt", 1, 1_700_000_000)
        })
        .unwrap();
    refuse_all("orbit-sgt-session", "1");

    // A suspended group refuses the same sessions before it reports the lifecycle.
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--suspend",
            "--json",
        ],
        b"",
    );
    refuse_all(LIEUTENANT, "2");

    // Nothing committed: the caller with no agent session still changes the group.
    let shown = home.show("g-23");
    assert_eq!(shown["revision"], 2);
    assert_eq!(shown["status"], "suspended");
    assert_eq!(shown["title"], Value::Null);
    assert_eq!(shown["seats"].as_array().unwrap().len(), 8);
    assert_eq!(
        history_kinds(&home.path()),
        [GroupChangeKind::Open, GroupChangeKind::Suspend]
    );
    let resumed = home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "2",
            "--resume",
            "--json",
        ],
        b"",
    );
    assert_eq!(resumed["status"], "active");

    // The active seat's session still refuses `colonel_required`, not `unauthorized_session`.
    for (args, input) in group_changes("3").into_iter().take(2) {
        home.refused_as(
            Some("orbit-lt-session-2"),
            &args,
            &input,
            "colonel_required",
        );
    }
}

#[test]
fn explicitly_selected_retired_seat_is_refused_while_start_all_skips_it() {
    let home = Home::new();
    home.open_staffed();
    let group = GroupId::try_new("g-23").unwrap();
    HomeStore::open(&home.path())
        .unwrap()
        .write_group(&group, |tx| {
            tx.seats().retire_planned("orbit-lt", 1_700_000_000)
        })
        .unwrap();

    let args = &["group", "start", "g-23", "--seat", "orbit-lt", "--json"];
    home.refused_as(Some("unbound"), args, b"", "unauthorized_session");
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--suspend",
            "--json",
        ],
        b"",
    );
    home.refused(args, b"", "group_state");
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "2",
            "--resume",
            "--json",
        ],
        b"",
    );
    let explicit = home.run(args, b"");
    assert!(!explicit.status.success(), "{explicit:?}");
    let error: Value = serde_json::from_slice(&explicit.stderr).unwrap();
    assert_eq!(error["code"], "seat_retired", "{error}");
    assert!(error.to_string().contains("orbit-lt"), "{error}");

    assert!(home.ledger().is_empty());
    let started = home.start();
    assert_eq!(started["seats"].as_array().unwrap().len(), 7);
    assert!(
        started["seats"]
            .as_array()
            .unwrap()
            .iter()
            .all(|seat| seat["seat"] != "orbit-lt")
    );
}

#[test]
fn retired_seat_is_retired_with_no_pending_start_in_group_staffing_output() {
    let home = Home::new();
    home.open("opening-1", PLAN);
    let retired = home.ok(
        &[
            "roster",
            "retire",
            "canon-lt",
            "--group",
            "g-23",
            "--confirm",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["seat"], "canon-lt");
    assert_eq!(retired["revision"], 2);

    // Preview and confirm in JSON: retired, no action, not counted as pending.
    for confirm in [false, true] {
        let mut args = vec!["group", "apply", "g-23", "--revision", "2", "--json"];
        if confirm {
            args.push("--confirm");
        }
        let applied = home.ok(&args, PLAN);
        assert_eq!(applied["agent_seats"], 8, "{applied}");
        assert_eq!(applied["pending_starts"], 7, "{applied}");
        let seat = seat_json(&applied, "canon-lt");
        assert_eq!(seat["start"], "retired", "{seat}");
        assert_eq!(seat["action"], Value::Null, "{seat}");
    }

    // Text preview shows the same start state and pending count.
    let preview = home.run(&["group", "apply", "g-23", "--revision", "2"], PLAN);
    assert!(preview.status.success(), "{preview:?}");
    let preview = String::from_utf8(preview.stdout).unwrap();
    assert!(preview.contains("retired"), "{preview}");
    assert!(preview.contains("7 starts pending"), "{preview}");

    // A resumed `group add` reports the same in JSON and text.
    let resumed = home.open("opening-1", PLAN);
    assert_eq!(resumed["outcome"], "resumed");
    assert_eq!(resumed["pending_starts"], 7, "{resumed}");
    let seat = seat_json(&resumed, "canon-lt");
    assert_eq!(seat["start"], "retired", "{seat}");
    assert_eq!(seat["action"], Value::Null, "{seat}");
    let resumed_text = home.run(
        &[
            "group",
            "add",
            "--attempt",
            "opening-1",
            "--scribe-id",
            "g-23",
        ],
        PLAN,
    );
    assert!(resumed_text.status.success(), "{resumed_text:?}");
    let resumed_text = String::from_utf8(resumed_text.stdout).unwrap();
    assert!(resumed_text.contains("retired"), "{resumed_text}");
    assert!(resumed_text.contains("7 starts pending"), "{resumed_text}");
}

#[test]
fn a_failed_first_read_creates_no_group_and_later_staffing_keeps_the_pinned_duties() {
    let home = Home::new();
    std::fs::remove_file(home.path().join("duty.toml")).unwrap();
    home.refused(
        &["group", "add", "--attempt", "opening-1", "--json"],
        PLAN,
        "duty_missing",
    );
    home.write_duty(b"[duty.global]\nending = \"not a phase\"\n");
    home.refused(
        &["group", "add", "--attempt", "opening-1", "--json"],
        PLAN,
        "invalid_duty",
    );
    assert!(!home.path().join("formation.sqlite3").exists());

    home.write_duty(DUTY);
    let opened = home.open("opening-1", PLAN);
    let pinned = opened["duty"]["digest"].as_str().unwrap().to_owned();
    assert!(pinned.starts_with("sha256:"), "{pinned}");

    // A retry after the file changes reads the original snapshot, not the edit.
    home.write_duty(b"[duty.global]\nstarting = \"Edited after opening.\"\n");
    let retried = home.open("opening-1", PLAN);
    assert_eq!(retried["outcome"], "resumed");
    assert_eq!(retried["duty"]["digest"], pinned.as_str());

    // Reinforcement after the file disappears staffs against the same snapshot.
    std::fs::remove_file(home.path().join("duty.toml")).unwrap();
    let reinforced = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &reinforced(),
    );
    assert_eq!(reinforced["applied"], true);
    assert_eq!(reinforced["duty"]["digest"], pinned.as_str());
    home.assert_only_the_database();
}

#[test]
fn open_suspend_and_resume_create_no_group_folder_until_the_first_save() {
    let home = Home::new();
    home.open("opening-1", PLAN);
    let reason = r#"host isn't up at "work\stage""#;
    let suspended = home.run(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--suspend",
            "--reason",
            reason,
        ],
        b"",
    );
    assert!(suspended.status.success(), "{suspended:?}");
    let suspended = String::from_utf8(suspended.stdout).unwrap();
    assert!(suspended.contains(&format!(" ({reason});")), "{suspended}");
    let shown = home.run(&["group", "show", "g-23"], b"");
    assert!(shown.status.success(), "{shown:?}");
    let shown = String::from_utf8(shown.stdout).unwrap();
    assert!(shown.contains(&format!(" ({reason})")), "{shown}");
    assert_eq!(home.show("g-23")["suspended_reason"], reason);
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "2",
            "--resume",
            "--json",
        ],
        b"",
    );
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "3",
            "--title",
            "nightly",
            "--json",
        ],
        b"",
    );
    home.join("orbit-lt", LIEUTENANT);
    home.assert_only_the_database();

    let source = home.root.path().join("verification.log");
    std::fs::write(&source, b"cargo test: ok\n").unwrap();
    let session = SessionId::try_new(LIEUTENANT).unwrap();
    let group = GroupId::try_new("g-23").unwrap();
    HomeStore::open(&home.path())
        .unwrap()
        .save_artifact(&SaveArtifact {
            group_id: &group,
            operation_id: &ArtifactOperationId::try_new("op-first-save").unwrap(),
            source: ArtifactSource::File {
                path: &source,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-lt",
                occupant_generation: 1,
                session_id: Some(&session),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: Some(4),
            at: 1,
        })
        .unwrap();
    let group_dir = home.path().join("groups").join("g-23");
    let entries: Vec<String> = std::fs::read_dir(&group_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(entries, ["artifacts"]);
}

#[test]
fn a_legacy_room_takes_no_group_writes() {
    let home = Home::new();
    legacy_room::create(&home.path().join("rooms/trial"), false);

    home.refused(
        &[
            "group",
            "apply",
            "trial",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        PLAN,
        "legacy_read_only",
    );
    home.refused(
        &[
            "group",
            "update",
            "trial",
            "--revision",
            "1",
            "--suspend",
            "--json",
        ],
        b"",
        "legacy_read_only",
    );
    home.refused(
        &[
            "group",
            "add",
            "--attempt",
            "opening-1",
            "--scribe-id",
            "trial",
            "--json",
        ],
        PLAN,
        "group_identity_conflict",
    );
    assert!(!home.path().join("formation.sqlite3").exists());
    let shown = home.show("trial");
    assert_eq!(shown["source"], "legacy_room");
    assert_eq!(shown["status"], "active");
}

fn stored_plan(home: &Path) -> GroupPlanRecord {
    let store = HomeStore::open(home).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    group.plan().unwrap().unwrap()
}

#[test]
fn provider_only_apply_previews_commits_and_refreshes_still_planned_starts() {
    let home = Home::new();
    let opened = home.open("opening-1", PLAN);
    let old_digest = opened["plan_digest"].as_str().unwrap().to_owned();
    let before_starts = stored_starts(&home.path());
    assert_eq!(
        stored_start(&before_starts, "orbit-lt").action,
        "join in a codex session: formation mail join orbit-lt --group g-23"
    );
    assert_eq!(
        stored_start(&before_starts, "orbit-sgt-1").action,
        "join in a codex session: formation mail join orbit-sgt-1 --group g-23"
    );

    let reprovided = edited(|plan| {
        plan["units"][1]["provider"] = json!("claude");
    });

    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &reprovided,
    );
    let new_digest = preview["plan_digest"].as_str().unwrap().to_owned();
    assert_ne!(new_digest, old_digest);
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["confirm_required"], true);
    assert_eq!(preview["added"], json!([]));
    assert_eq!(preview["changed"], json!(["orbit-lt", "orbit-sgt-1"]));
    assert_eq!(preview["removed"], json!([]));
    assert_eq!(preview["unchanged"], 6);
    for seat in ["orbit-lt", "orbit-sgt-1"] {
        let entry = seat_json(&preview, seat);
        assert_eq!(entry["provider"], "claude");
        assert_eq!(
            entry["action"],
            format!("join in a claude session: formation mail join {seat} --group g-23")
        );
    }

    // Preview commits nothing to group_plan or group_seat_start.
    let unapplied = home.show("g-23");
    assert_eq!(unapplied["revision"], 1);
    let plan_before = stored_plan(&home.path());
    assert_eq!(plan_before.revision, 1);
    assert_eq!(plan_before.digest, old_digest);
    let plan_before_json: Value = serde_json::from_str(&plan_before.plan).unwrap();
    assert_eq!(plan_before_json["units"][1]["provider"], "codex");
    assert!(
        stored_start(&stored_starts(&home.path()), "orbit-lt")
            .action
            .contains("in a codex session")
    );

    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &reprovided,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["confirm_required"], false);
    assert_eq!(applied["revision"], 2);
    assert_eq!(applied["plan_digest"], new_digest.as_str());
    assert_eq!(applied["added"], json!([]));
    assert_eq!(applied["changed"], json!(["orbit-lt", "orbit-sgt-1"]));
    assert_eq!(applied["removed"], json!([]));
    assert_eq!(applied["unchanged"], 6);

    let after_starts = stored_starts(&home.path());
    for seat in ["orbit-lt", "orbit-sgt-1"] {
        let start = stored_start(&after_starts, seat);
        assert_eq!(start.state, SeatStartState::Planned);
        assert_eq!(start.planned_revision, 2);
        assert_eq!(
            start.action,
            format!("join in a claude session: formation mail join {seat} --group g-23")
        );
    }
    let untouched = stored_start(&after_starts, "scribe-lt");
    assert_eq!(untouched.planned_revision, 1);
    assert_eq!(
        untouched.action,
        "join in a codex session: formation mail join scribe-lt --group g-23"
    );

    let shown = home.show("g-23");
    assert_eq!(shown["revision"], 2);
    let plan_after = stored_plan(&home.path());
    assert_eq!(plan_after.revision, 2);
    assert_eq!(plan_after.digest, new_digest);
    let plan_after_json: Value = serde_json::from_str(&plan_after.plan).unwrap();
    assert_eq!(plan_after_json["units"][1]["provider"], "claude");
    for unit_id in ["orbit", "orbit-squad-1"] {
        let shown_unit = home.ok(&["unit", "show", unit_id, "--group", "g-23", "--json"], b"");
        assert_eq!(shown_unit["provider"], "claude");
    }

    // Re-applying the same plan at the new revision is a no-op.
    let replay = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &reprovided,
    );
    assert_eq!(replay["applied"], false);
    assert_eq!(replay["confirm_required"], false);
    assert_eq!(replay["changed"], json!([]));
    assert_eq!(replay["unchanged"], 8);
    assert_eq!(replay["revision"], 2);
}

#[test]
fn combined_provider_change_updates_added_removed_and_still_planned_starts() {
    let home = Home::new();
    home.open("opening-1", PLAN);
    home.join("orbit-lt", LIEUTENANT);
    home.sql(
        "UPDATE group_seat_start SET state = 'starting'
          WHERE group_id = 'g-23' AND seat = 'scribe-lt';",
    );

    let added_and_reprovided = edited(|plan| {
        let units = plan["units"].as_array_mut().unwrap();
        units[1]["provider"] = json!("claude");
        units[3]["provider"] = json!("gemini");
        units.push(json!({"id": "orbit-squad-1", "kind": "squad", "parent": "orbit"}));
        units.push(json!({"id": "dashboard", "kind": "squad", "parent": "orbit"}));
    });

    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &added_and_reprovided,
    );
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["confirm_required"], true);
    assert_eq!(preview["added"], json!(["orbit-sgt-2"]));
    assert_eq!(
        preview["changed"],
        json!(["orbit-lt", "orbit-sgt-1", "scribe-lt"])
    );
    assert_eq!(preview["removed"], json!([]));
    assert_eq!(preview["unchanged"], 5);
    assert_eq!(seat_json(&preview, "orbit-lt")["start"], "joined");
    assert_eq!(seat_json(&preview, "orbit-lt")["action"], Value::Null);
    assert_eq!(seat_json(&preview, "orbit-lt")["provider"], "claude");
    for seat in ["orbit-sgt-1", "orbit-sgt-2"] {
        let entry = seat_json(&preview, seat);
        assert_eq!(entry["start"], "planned");
        assert_eq!(entry["provider"], "claude");
        assert_eq!(
            entry["action"],
            format!("join in a claude session: formation mail join {seat} --group g-23")
        );
    }
    let scribe_preview = seat_json(&preview, "scribe-lt");
    assert_eq!(scribe_preview["start"], "starting");
    assert_eq!(scribe_preview["provider"], "gemini");
    assert_eq!(
        scribe_preview["action"],
        "join in a codex session: formation mail join scribe-lt --group g-23"
    );

    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &added_and_reprovided,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 2);
    assert_eq!(applied["added"], json!(["orbit-sgt-2"]));
    assert_eq!(
        applied["changed"],
        json!(["orbit-lt", "orbit-sgt-1", "scribe-lt"])
    );
    assert_eq!(applied["removed"], json!([]));
    assert_eq!(applied["unchanged"], 5);

    let starts_after_add = stored_starts(&home.path());
    for seat in ["orbit-lt", "orbit-sgt-1", "orbit-sgt-2"] {
        let start = stored_start(&starts_after_add, seat);
        assert_eq!(start.state, SeatStartState::Planned);
        assert_eq!(start.planned_revision, 2);
        assert_eq!(
            start.action,
            format!("join in a claude session: formation mail join {seat} --group g-23")
        );
    }
    let scribe_after_add = stored_start(&starts_after_add, "scribe-lt");
    assert_eq!(scribe_after_add.state, SeatStartState::Starting);
    assert_eq!(scribe_after_add.planned_revision, 1);
    assert_eq!(
        scribe_after_add.action,
        "join in a codex session: formation mail join scribe-lt --group g-23"
    );

    // Combine removing the unjoined seat with another provider change.
    let removed_and_reprovided = edited(|plan| {
        let units = plan["units"].as_array_mut().unwrap();
        units[1]["provider"] = json!("gemini");
        units[3]["provider"] = json!("gemini");
    });
    let removed = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &removed_and_reprovided,
    );
    assert_eq!(removed["applied"], true);
    assert_eq!(removed["revision"], 3);
    assert_eq!(removed["added"], json!([]));
    assert_eq!(removed["changed"], json!(["orbit-lt", "orbit-sgt-1"]));
    assert_eq!(removed["removed"], json!(["orbit-sgt-2"]));
    assert_eq!(removed["unchanged"], 6);
    assert_eq!(
        seat_json(&removed, "orbit-sgt-1")["action"],
        "join in a gemini session: formation mail join orbit-sgt-1 --group g-23"
    );

    let starts_after_remove = stored_starts(&home.path());
    assert!(
        !starts_after_remove
            .iter()
            .any(|start| start.seat == "orbit-sgt-2")
    );
    for seat in ["orbit-lt", "orbit-sgt-1"] {
        let start = stored_start(&starts_after_remove, seat);
        assert_eq!(start.state, SeatStartState::Planned);
        assert_eq!(start.planned_revision, 3);
        assert_eq!(
            start.action,
            format!("join in a gemini session: formation mail join {seat} --group g-23")
        );
    }
}

#[test]
fn group_start_reports_joined_manual_seats_and_uses_an_antigravity_article() {
    let plan = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            {"id": "hq", "kind": "battalion"},
            {
                "id": "formation",
                "kind": "platoon",
                "parent": "hq",
                "repo": "formation",
                "provider": "antigravity",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let home = Home::new();
    let opened = home.open("opening-antigravity", &plan);
    assert_eq!(
        seat_json(&opened, "formation-lt")["action"],
        "join in an antigravity session: formation mail join formation-lt --group g-23"
    );
    home.join("0-colonel", "opening-session");

    let json_report = home.ok(&["group", "start", "g-23", "--json"], b"");
    assert_eq!(json_report["online"], 0);
    assert_eq!(json_report["pending_manual"], 2);
    let seats = json_report["seats"].as_array().unwrap();
    let colonel = seats
        .iter()
        .find(|seat| seat["seat"] == "0-colonel")
        .unwrap();
    assert_eq!(colonel["outcome"], "joined", "{colonel}");
    assert_eq!(colonel["start"], "planned", "{colonel}");
    let colonel_action = colonel["action"].as_str().unwrap();
    assert!(
        colonel_action.contains("already joined") && !colonel_action.contains("mail join"),
        "{colonel_action}"
    );
    let lt = seats
        .iter()
        .find(|seat| seat["seat"] == "formation-lt")
        .unwrap();
    assert_eq!(lt["outcome"], "manual", "{lt}");
    assert_eq!(lt["start"], "planned", "{lt}");
    assert_eq!(
        lt["action"],
        "join in an antigravity session: formation mail join formation-lt --group g-23"
    );

    let human = home.run(&["group", "start", "g-23"], b"");
    assert!(human.status.success(), "{human:?}");
    let text = String::from_utf8(human.stdout).unwrap();
    assert!(
        text.contains("1 joined (unverified), 1 awaiting manual start"),
        "{text}"
    );
    assert!(text.contains("already joined"), "{text}");
    assert!(text.contains("in an antigravity session"), "{text}");
    assert!(!text.contains("a antigravity"), "{text}");

    // `duty list` and `duty show` refuse `--group` without `--assigned` and accept it with
    // `--assigned`, matching their `--help` contract.
    let refused_list = home.run(&["duty", "list", "--group", "g-23", "--json"], b"");
    assert_eq!(refused_list.status.code(), Some(2), "{refused_list:?}");
    let refused_show = home.run(
        &["duty", "show", "colonel", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(refused_show.status.code(), Some(2), "{refused_show:?}");
    let assigned_list = home.ok(
        &["duty", "list", "--assigned", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(
        assigned_list.as_array().unwrap().len(),
        2,
        "{assigned_list}"
    );
    let assigned_show = home.ok(
        &[
            "duty",
            "show",
            "0-colonel",
            "--assigned",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(assigned_show[0]["seat"], "0-colonel", "{assigned_show}");
}
