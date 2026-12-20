//! `formation group add|check|apply|update`: opening, staffing and suspending a group through the
//! built CLI.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[allow(dead_code, reason = "this crate uses the stdin helper")]
mod support;

use cw_testkit::TempRoot;
use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactOperationId, ArtifactSource, ArtifactVisibility,
    GroupChangeKind, SaveArtifact,
};
use formation_store::{GroupId, HomeStore, SessionId};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PLAN: &[u8] = include_bytes!("../../../examples/plan.json");

const DUTY: &[u8] = include_bytes!("../../../examples/duty.toml");

/// The session that holds `orbit-lt` once it joins.
const LIEUTENANT: &str = "orbit-lt-session";

/// A temp root whose Formation home is the default `~/.formation`, with the example duties.
struct Home {
    root: TempRoot,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            root: TempRoot::new("FORMATION").unwrap(),
        };
        home.write_duty(DUTY);
        home
    }

    fn path(&self) -> PathBuf {
        self.root.home().join(".formation")
    }

    fn write_duty(&self, bytes: &[u8]) {
        let home = self.path();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(home.join("duty.toml"), bytes).unwrap();
        std::fs::set_permissions(
            home.join("duty.toml"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
    }

    fn command(&self, session: Option<&str>) -> Command {
        let mut command = self.root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .env_remove("FORMATION_HOME")
            .env_remove("FORMATION_GROUP")
            .env_remove("FORMATION_ROOM")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            command.env("CODEX_THREAD_ID", session);
        }
        command
    }

    fn run_as(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Output {
        let mut command = self.command(session);
        command.args(["--cli-version", "2"]).args(args);
        support::output_with_input(&mut command, self.root.path(), input)
    }

    fn run(&self, args: &[&str], input: &[u8]) -> Output {
        self.run_as(None, args, input)
    }

    fn ok_as(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Value {
        let out = self.run_as(session, args, input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn ok(&self, args: &[&str], input: &[u8]) -> Value {
        self.ok_as(None, args, input)
    }

    fn refused_as(&self, session: Option<&str>, args: &[&str], input: &[u8], code: &str) -> i32 {
        let out = self.run_as(session, args, input);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}: {error}");
        out.status.code().unwrap()
    }

    fn refused(&self, args: &[&str], input: &[u8], code: &str) -> i32 {
        self.refused_as(None, args, input, code)
    }

    fn open(&self, attempt: &str, input: &[u8]) -> Value {
        self.ok(
            &[
                "group",
                "add",
                "--attempt",
                attempt,
                "--scribe-id",
                "g-23",
                "--json",
            ],
            input,
        )
    }

    fn groups(&self) -> Vec<Value> {
        let out = self.run(&["group", "list", "--json"], b"");
        assert!(out.status.success(), "{out:?}");
        let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
        listed["groups"].as_array().unwrap().clone()
    }

    fn show(&self, group: &str) -> Value {
        self.ok(&["group", "show", group, "--json"], b"")
    }

    fn join(&self, seat: &str, session: &str) {
        self.ok_as(
            Some(session),
            &["mail", "join", seat, "--group", "g-23", "--json"],
            b"",
        );
    }

    /// Run one statement against `formation.sqlite3` through Python's sqlite3 module, as an
    /// outside writer would, to inject or clear a fault deterministically.
    fn sql(&self, statement: &str) {
        let mut command = self.root.command("python3");
        command.args([
            "-c",
            "import sqlite3, sys\n\
             conn = sqlite3.connect(sys.argv[1])\n\
             conn.executescript(sys.argv[2])\n\
             conn.close()",
            self.path().join("formation.sqlite3").to_str().unwrap(),
            statement,
        ]);
        let out = support::output_with_input(&mut command, self.root.path(), b"");
        assert!(out.status.success(), "{statement}: {out:?}");
    }

    /// Only the database and its duties: no room databases, session pointers or group folders.
    fn assert_only_the_database(&self) {
        let home = self.path();
        for absent in ["rooms", "sessions", "groups", "seats"] {
            assert!(!home.join(absent).exists(), "{absent} was created");
        }
    }
}

/// The example plan with a second, explicitly declared squad in the orbit platoon.
fn reinforced() -> Vec<u8> {
    let mut plan: Value = serde_json::from_slice(PLAN).unwrap();
    let units = plan["units"].as_array_mut().unwrap();
    units.push(json!({"id": "orbit-squad-1", "kind": "squad", "parent": "orbit"}));
    units.push(json!({"id": "dashboard", "kind": "squad", "parent": "orbit"}));
    serde_json::to_vec(&plan).unwrap()
}

/// The example plan changed by `edit`.
fn edited(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut plan: Value = serde_json::from_slice(PLAN).unwrap();
    edit(&mut plan);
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

fn history_kinds(home: &Path) -> Vec<GroupChangeKind> {
    let store = HomeStore::open(home).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    group
        .history()
        .unwrap()
        .into_iter()
        .map(|change| change.kind)
        .collect()
}

#[test]
fn replayed_opening_after_an_injected_interruption_finds_one_group_and_eight_planned_seats() {
    let home = Home::new();
    HomeStore::create(&home.path())
        .unwrap()
        .write(|_| Ok(()))
        .unwrap();
    // Interrupt the opening transaction after the group, attempt, duties and most starts.
    home.sql(
        "CREATE TRIGGER inject_interruption BEFORE INSERT ON group_seat_start
         WHEN NEW.seat = 'canon-lt'
         BEGIN SELECT RAISE(ABORT, 'injected interruption'); END;",
    );
    let args = ["group", "add", "--attempt", "sample-opening", "--json"];
    let out = home.run(&args, PLAN);
    assert!(!out.status.success(), "{out:?}");
    assert!(home.groups().is_empty());
    home.sql("DROP TRIGGER inject_interruption;");

    let created = home.ok(&args, PLAN);
    assert_eq!(created["outcome"], "created");
    let id = created["group"].as_str().unwrap().to_owned();
    assert!(id.starts_with("local-"), "{id}");
    assert_eq!(created["id_origin"], "local");
    for replay in [home.ok(&args, PLAN), home.ok(&args, PLAN)] {
        assert_eq!(replay["outcome"], "resumed");
        assert_eq!(replay["group"], id.as_str());
        assert_eq!(replay["revision"], 1);
        assert_eq!(replay["agent_seats"], 8);
        assert_eq!(replay["pending_starts"], 8);
        assert_eq!(replay["battalion"], "hq");
        assert_eq!(replay["colonel"], "0-colonel");
        assert_eq!(replay["grants_routes"], false);
        assert_eq!(seat_names(&replay), seat_names(&created));
    }
    let groups = home.groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["seats"]["planned"], 8);
    let shown = home.show(&id);
    assert_eq!(shown["revision"], 1);
    assert_eq!(shown["seats"].as_array().unwrap().len(), 8);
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

    let refusals: [(&[&str], Vec<u8>, &str, i32); 8] = [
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

    let suspended = home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--suspend",
            "--reason",
            "host upgrade",
            "--json",
        ],
        b"",
    );
    assert_eq!(suspended["status"], "suspended");
    assert_eq!(suspended["revision"], 2);
    assert_eq!(suspended["joined_seats"], 1);
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &reinforced(),
        "group_state",
    );
    let held = home.show("g-23");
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
fn a_legacy_room_stays_on_its_existing_writer() {
    let home = Home::new();
    let mut join = home.command(Some("chief-session"));
    join.args(["mail", "join", "chief", "--room", "trial", "--json"]);
    let joined = support::output_with_input(&mut join, home.root.path(), b"");
    assert!(joined.status.success(), "{joined:?}");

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
        "legacy_writer",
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
        "legacy_writer",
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
