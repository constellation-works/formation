//! `formation group add|check|apply|update`: opening, staffing and suspending a group through the
//! built CLI.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[path = "support/evidence.rs"]
mod evidence;
#[path = "support/legacy_room.rs"]
mod legacy_room;
#[allow(dead_code, reason = "this crate uses the stdin helper")]
mod support;

use cw_testkit::TempRoot;
use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactOperationId, ArtifactSource, ArtifactStatus, ArtifactVisibility,
    BeginSeatStart, ConfirmSeatStart, GroupChangeKind, GroupLifecycle, GroupPlanRecord,
    SaveArtifact, SeatStart, SeatStartState,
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

/// A fake host adapter for both provider families. It appends each request to
/// `~/fake-host/ledger`, starts sessions named `<provider>-<seat>-<n>`, answers status queries by
/// start token or session ID, and renames chats. Files under `~/fake-host/` steer one request:
/// `<seat>.reply` replaces the start reply, `<seat>.status-reply` replaces the status reply,
/// `<seat>.fail` makes one start exit non-zero before any session exists, `<seat>.kill` records
/// the session and then kills Formation mid-launch, `<seat>.hook` runs one shell snippet inside
/// the in-flight start request before replying, `<seat>.status-hook` runs one shell snippet
/// inside a status query before replying, `<seat>.status-kill` kills Formation inside a status
/// query, `<seat>.rename-hook` runs one shell snippet inside a rename before replying,
/// `<seat>.headless` reports a headless session and
/// `<provider>.rename-unsupported` refuses renames.
const FAKE_HOST: &str = r#"#!/bin/sh
provider=${0##*/formation-host-}
dir="$HOME/fake-host"
mkdir -p "$dir/sessions"
op=$1
shift
seat= token= model= effort= session= title= workspace=
while [ $# -gt 0 ]; do
  case $1 in
    --seat) seat=$2 ;;
    --token) token=$2 ;;
    --model) model=$2 ;;
    --effort) effort=$2 ;;
    --session) session=$2 ;;
    --title) title=$2 ;;
    --workspace) workspace=$2 ;;
  esac
  shift 2
done
printf '%s|%s|%s|model=%s|effort=%s|workspace=%s|title=%s\n' "$op" "$seat" "$provider" "$model" \
  "$effort" "$workspace" "$title" >> "$dir/ledger"
case $op in
start)
  if [ -f "$dir/$seat.fail" ]; then
    rm -f "$dir/$seat.fail"
    echo "launcher crashed" >&2
    exit 1
  fi
  if [ -f "$dir/$seat.reply" ]; then
    cat "$dir/$seat.reply"
    exit 0
  fi
  n=$(grep -c "^start|$seat|" "$dir/ledger")
  headless=false
  [ -f "$dir/$seat.headless" ] && headless=true
  format='{"session_id":"%s-%s-%s","provider":"%s",'
  format="$format"'"model":"%s","effort":"%s","headless":%s}'
  reply=$(printf "$format" "$provider" "$seat" "$n" "$provider" "$model" "$effort" "$headless")
  printf '%s\n' "$reply" > "$dir/sessions/$token"
  if [ -f "$dir/$seat.kill" ]; then
    rm -f "$dir/$seat.kill"
    kill -9 "$PPID"
    exit 0
  fi
  if [ -f "$dir/$seat.hook" ]; then
    hook="$dir/$seat.hook"
    mv "$hook" "$hook.ran"
    sh "$hook.ran" || exit 1
  fi
  printf '%s\n' "$reply"
  ;;
status)
  if [ -f "$dir/$seat.status-kill" ]; then
    rm -f "$dir/$seat.status-kill"
    kill -9 "$PPID"
    exit 0
  fi
  if [ -f "$dir/$seat.status-hook" ]; then
    hook="$dir/$seat.status-hook"
    mv "$hook" "$hook.ran"
    sh "$hook.ran" || exit 1
  fi
  if [ -f "$dir/$seat.status-reply" ]; then
    cat "$dir/$seat.status-reply"
    exit 0
  fi
  if [ -n "$session" ]; then
    for file in "$dir"/sessions/*; do
      if grep -q "\"session_id\":\"$session\"" "$file" 2>/dev/null; then
        cat "$file"
        exit 0
      fi
    done
  elif [ -f "$dir/sessions/$token" ]; then
    cat "$dir/sessions/$token"
    exit 0
  fi
  echo '{"session_id":null}'
  ;;
rename)
  if [ -f "$dir/$seat.rename-hook" ]; then
    hook="$dir/$seat.rename-hook"
    mv "$hook" "$hook.ran"
    sh "$hook.ran" || exit 1
  fi
  if [ -f "$dir/$provider.rename-unsupported" ]; then
    echo '{"unsupported":true}'
  else
    echo '{"renamed":true}'
  fi
  ;;
esac
"#;

/// The opening chat's session, which takes the colonel seat by joining.
const OPENING: &str = "claude-opening";

/// Tables whose rows never show use, each with what writes it.
const HARMLESS_TABLES: &[(&str, &str)] = &[
    (
        "group_audit",
        "every command, beside the row that it changed",
    ),
    ("group_duty_snapshot", "opening"),
    (
        "group_history",
        "every change of the revision, beside the row that it changed",
    ),
    ("group_plan", "opening, and each change of the plan"),
    (
        "group_record",
        "opening, and each change of the group itself",
    ),
    (
        "group_roster_application",
        "opening, and each change of the roster",
    ),
    (
        "group_roster_route",
        "nothing now: older rosters named their routes",
    ),
    (
        "group_roster_seat_workspace",
        "opening, and each change of a seat's repositories",
    ),
    (
        "group_roster_workspace",
        "nothing now: older rosters described their repositories",
    ),
    (
        "group_seat_history",
        "joining and leaving, beside the row in group_seat that decides",
    ),
    ("home_store", "creating the database"),
    ("opening_attempt", "opening"),
];

/// Tables whose rows count by what they hold, each covered case by case below.
const CONDITIONAL_TABLES: &[&str] = &[
    "group_hook_waiter",
    "group_roster_seat",
    "group_seat",
    "group_seat_start",
    "group_sequence",
    "group_unit",
];

/// Tables where any row of the group means it was used.
const USED_TABLES: &[&str] = &[
    "group_artifact",
    "group_duty_event",
    "group_grant",
    "group_handoff_archive",
    "group_handoff_draft",
    "group_house_catalog",
    "group_house_subject",
    "group_import",
    "group_message",
    "group_mode",
    "group_predecessor",
    "group_request",
    "group_rule",
    "group_seat_card",
    "group_seat_card_line",
    "group_session_route",
    "group_transfer",
    "group_unit_private",
    "group_watch_failure",
    "group_watch_handover",
    "group_watch_notice",
    "group_watch_participant",
    "group_watch_reader",
    "group_watch_set",
];

/// Seats in the four-repo order the opening order lists, colonel and major first.
const ORDER: [&str; 8] = [
    "0-colonel",
    "0-maj-architecture",
    "orbit-lt",
    "orbit-sgt-1",
    "formation-lt",
    "formation-sgt-1",
    "scribe-lt",
    "canon-lt",
];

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
        self.command_for(Path::new(env!("CARGO_BIN_EXE_formation")), session)
    }

    fn command_for(&self, binary: &Path, session: Option<&str>) -> Command {
        let mut command = self.root.command(binary);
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

    fn run_as(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Output {
        let mut command = self.command(session);
        command.args(args);
        support::output_with_input(&mut command, self.root.path(), input)
    }

    fn run(&self, args: &[&str], input: &[u8]) -> Output {
        self.run_as(None, args, input)
    }

    fn ok_as(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Value {
        let out = self.run_as(session, args, input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        support::hook::assert_diagnostics(&out, args, session.is_some());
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

impl Home {
    /// Install the fake adapters and register the opening chat's session with the claude host.
    fn install_fake_hosts(&self) {
        let bin = self.root.bin();
        std::fs::create_dir_all(&bin).unwrap();
        for provider in ["codex", "claude"] {
            let path = bin.join(format!("formation-host-{provider}"));
            std::fs::write(&path, FAKE_HOST).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let sessions = self.fake_dir().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::write(
            sessions.join("opening"),
            format!(
                r#"{{"session_id":"{OPENING}","provider":"claude","model":"opus","effort":"high"}}"#
            ),
        )
        .unwrap();
    }

    fn fake_dir(&self) -> PathBuf {
        self.root.home().join("fake-host")
    }

    /// Steer the fake host with one control file.
    fn steer(&self, name: &str, contents: &str) {
        std::fs::write(self.fake_dir().join(name), contents).unwrap();
    }

    fn unsteer(&self, name: &str) {
        std::fs::remove_file(self.fake_dir().join(name)).unwrap();
    }

    /// Every host request so far, as `op|seat|provider|model=..|effort=..|workspace=..|title=..`.
    fn ledger(&self) -> Vec<String> {
        std::fs::read_to_string(self.fake_dir().join("ledger"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn requests(&self, op: &str, seat: &str) -> Vec<String> {
        let prefix = format!("{op}|{seat}|");
        self.ledger()
            .into_iter()
            .filter(|line| line.starts_with(&prefix))
            .collect()
    }

    /// Open the staffed order as g-23 and join the colonel from the opening chat.
    fn open_staffed(&self) {
        self.install_fake_hosts();
        self.open("opening-1", &staffed_plan());
        self.join("0-colonel", OPENING);
    }

    fn start_as(&self, session: Option<&str>, extra: &[&str]) -> Value {
        let mut args = vec!["group", "start", "g-23", "--json"];
        args.extend_from_slice(extra);
        self.ok_as(session, &args, b"")
    }

    fn start(&self) -> Value {
        self.start_as(None, &[])
    }

    fn hook_delivers(&self, session: &str) -> bool {
        let mut command = self.command(None);
        command.args(["hook", "--provider", "codex", "--event", "user-prompt"]);
        let input = json!({
            "session_id": session,
            "hook_event_name": "UserPromptSubmit",
            "prompt": "next",
        });
        let out = support::output_with_input(
            &mut command,
            self.root.path(),
            &serde_json::to_vec(&input).unwrap(),
        );
        assert!(out.status.success(), "{out:?}");
        !out.stdout.is_empty()
    }

    /// No session pointer, room database or seat or group folder anywhere in the home, and no
    /// lock file but a planned seat's start lock.
    fn assert_no_pointer_or_lock_files(&self) {
        self.assert_only_the_database();
        let starts = self.path().join("starts").join("g-23");
        let mut pending = vec![self.path()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    let start_lock = name
                        .strip_suffix(".lock")
                        .is_some_and(|seat| dir == starts && ORDER.contains(&seat));
                    assert!(
                        start_lock || !name.ends_with(".lock"),
                        "lock file {}",
                        path.display()
                    );
                }
            }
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
    let guidance = include_str!("../../../docs/usage.md")
        .lines()
        .find(|line| line.starts_with("`formation group apply <group>"))
        .unwrap();
    assert!(
        guidance.contains("refuses `group apply` with `group_state`, with or without `--confirm`")
    );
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

fn seat_json<'a>(staffing: &'a Value, name: &str) -> &'a Value {
    staffing["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == name)
        .unwrap()
}

fn stored_plan(home: &Path) -> GroupPlanRecord {
    let store = HomeStore::open(home).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    group.plan().unwrap().unwrap()
}

fn stored_starts(home: &Path) -> Vec<SeatStart> {
    let store = HomeStore::open(home).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    group.seat_starts().unwrap()
}

fn stored_start<'a>(starts: &'a [SeatStart], name: &str) -> &'a SeatStart {
    starts.iter().find(|start| start.seat == name).unwrap()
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

/// The example opening order with a provider, model and effort for every commander.
fn staffed_plan() -> Vec<u8> {
    edited(|plan| {
        let units = plan["units"].as_array_mut().unwrap();
        units[0]["provider"] = json!("claude");
        units[0]["model"] = json!("opus");
        units[0]["effort"] = json!("high");
        for (index, model, effort) in [
            (1, "sol", "high"),
            (2, "opus", "high"),
            (3, "sol", "medium"),
            (4, "sonnet", "medium"),
        ] {
            units[index]["model"] = json!(model);
            units[index]["effort"] = json!(effort);
        }
        let advisor = &mut plan["advisors"][0];
        advisor["provider"] = json!("claude");
        advisor["model"] = json!("opus");
        advisor["effort"] = json!("high");
    })
}

fn pickup<'a>(report: &'a Value, seat: &str) -> &'a Value {
    report["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["seat"] == seat)
        .unwrap_or_else(|| panic!("{seat} missing from {report}"))
}

#[test]
fn an_interrupted_launch_retries_only_the_missing_start_across_eight_agent_seats() {
    let home = Home::new();
    home.open_staffed();
    // The scribe launch reaches the host, which starts its session, and then Formation dies
    // before it can record the reply.
    home.steer("scribe-lt.kill", "");
    let out = home.run(&["group", "start", "g-23", "--json"], b"");
    assert!(!out.status.success(), "{out:?}");

    let starts = stored_starts(&home.path());
    for seat in &ORDER[..6] {
        assert_eq!(
            stored_start(&starts, seat).state,
            SeatStartState::Online,
            "{seat}"
        );
    }
    let interrupted = stored_start(&starts, "scribe-lt");
    assert_eq!(interrupted.state, SeatStartState::Starting);
    assert!(interrupted.token.is_some());
    assert_eq!(interrupted.session_id, None);
    assert_eq!(
        stored_start(&starts, "canon-lt").state,
        SeatStartState::Planned
    );
    // The uncertain start holds the seat against a join from an unverified session.
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "scribe-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    // The retry reconciles the uncertain start by its token and launches only the missing seat.
    let retried = home.start();
    assert_eq!(pickup(&retried, "scribe-lt")["outcome"], "reconciled");
    assert_eq!(
        pickup(&retried, "scribe-lt")["session_id"],
        "codex-scribe-lt-1"
    );
    assert_eq!(pickup(&retried, "canon-lt")["outcome"], "launched");
    for seat in &ORDER[..6] {
        assert_eq!(pickup(&retried, seat)["outcome"], "online", "{seat}");
    }
    assert_eq!(retried["agent_seats"], 8);
    assert_eq!(retried["online"], 8);
    assert_eq!(retried["pending_manual"], 0);
    assert_eq!(retried["failed"], 0);
    let colonel = pickup(&retried, "0-colonel");
    assert_eq!(colonel["session_id"], OPENING);
    assert_eq!(colonel["host_provider"], "claude");
    assert_eq!(colonel["host_model"], "opus");
    assert_eq!(colonel["host_effort"], "high");
    assert_eq!(pickup(&retried, "scribe-lt")["host_model"], "sol");
    assert_eq!(pickup(&retried, "scribe-lt")["host_effort"], "medium");
    let launched: Vec<String> = home
        .ledger()
        .into_iter()
        .filter(|line| line.starts_with("start|"))
        .collect();
    assert_eq!(launched.len(), 7, "{launched:#?}");
    for seat in &ORDER[1..] {
        assert_eq!(home.requests("start", seat).len(), 1, "{seat}");
    }
    assert!(home.requests("start", "0-colonel").is_empty());
    let sessions: std::collections::BTreeSet<String> = retried["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| seat["session_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(sessions.len(), 8);

    // A further run changes nothing and starts nobody; staffing shows eight online seats.
    let again = home.start();
    assert_eq!(again["online"], 8);
    assert_eq!(
        home.ledger()
            .iter()
            .filter(|line| line.starts_with("start|"))
            .count(),
        7
    );
    let staffing = home.open("opening-1", &staffed_plan());
    assert_eq!(staffing["agent_seats"], 8);
    assert_eq!(staffing["pending_starts"], 0);
    for seat in ORDER {
        assert_eq!(seat_json(&staffing, seat)["start"], "online", "{seat}");
    }
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn unrecognized_status_replies_leave_an_uncertain_start_untouched_until_an_explicit_negative() {
    let home = Home::new();
    home.open_staffed();
    // The first launch exits non-zero before any session exists, leaving a starting token
    // whose outcome is unknown.
    home.steer("orbit-lt.fail", "");
    let failed = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&failed, "orbit-lt");
    assert_eq!(entry["outcome"], "uncertain", "{entry}");
    assert_eq!(entry["start"], "starting", "{entry}");
    let token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);

    // Only the explicit {"session_id":null} negative proves no session started. An empty
    // or otherwise unrecognized status object must not authorize a second start: the seat
    // stays uncertain and keeps its token.
    for reply in ["{}", r#"{"unrelated":true}"#, r#"{"provider":"codex"}"#] {
        home.steer("orbit-lt.status-reply", reply);
        let retried = home.start_as(None, &["--seat", "orbit-lt"]);
        let entry = pickup(&retried, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{reply}: {entry}");
        assert_eq!(entry["start"], "starting", "{reply}: {entry}");
        assert_eq!(
            stored_start(&stored_starts(&home.path()), "orbit-lt")
                .token
                .as_deref(),
            Some(token.as_str()),
            "{reply}"
        );
        assert_eq!(home.requests("start", "orbit-lt").len(), 1, "{reply}");
    }
    assert_eq!(home.requests("status", "orbit-lt").len(), 3);

    // With the explicit negative restored, the retry supersedes the token and relaunches.
    home.unsteer("orbit-lt.status-reply");
    let relaunched = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&relaunched, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(home.requests("start", "orbit-lt").len(), 2);
    assert_ne!(
        stored_start(&stored_starts(&home.path()), "orbit-lt")
            .token
            .as_deref(),
        Some(token.as_str())
    );
}

#[test]
fn missing_adapter_keeps_uncertain_start_visible_while_planned_seat_stays_manual() {
    let home = Home::new();
    home.open_staffed();
    let codex_bin = home.root.bin().join("formation-host-codex");
    let saved_codex = std::fs::read(&codex_bin).unwrap();
    let restore_codex = || {
        std::fs::write(&codex_bin, &saved_codex).unwrap();
        std::fs::set_permissions(&codex_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    };

    // 1. A genuinely planned seat with no adapter stays manual with a usable join action.
    std::fs::remove_file(&codex_bin).unwrap();
    let manual = home.start_as(None, &["--seat", "orbit-sgt-1"]);
    let planned = pickup(&manual, "orbit-sgt-1");
    assert_eq!(planned["outcome"], "manual", "{planned}");
    assert_eq!(planned["start"], "planned", "{planned}");
    assert_eq!(manual["pending_manual"], 1);
    assert_eq!(manual["uncertain"], 0);
    let join_action = planned["action"].as_str().unwrap();
    assert!(
        join_action.contains("formation mail join orbit-sgt-1 --group g-23"),
        "{join_action}"
    );
    let joined = home.ok_as(
        Some("manual-orbit-sgt"),
        &["mail", "join", "orbit-sgt-1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(joined["generation"], 1);

    // 2. An interrupted launch whose adapter disappears stays uncertain, keeps its pending
    // token, names the reconciliation command (not mail join), and reconciles once restored.
    restore_codex();
    home.steer("scribe-lt.kill", "");
    let out = home.run(
        &["group", "start", "g-23", "--seat", "scribe-lt", "--json"],
        b"",
    );
    assert!(!out.status.success(), "{out:?}");
    let pending_token = stored_start(&stored_starts(&home.path()), "scribe-lt")
        .token
        .clone()
        .unwrap();
    std::fs::remove_file(&codex_bin).unwrap();

    let missing = home.start_as(None, &["--seat", "scribe-lt"]);
    let uncertain = pickup(&missing, "scribe-lt");
    assert_eq!(uncertain["outcome"], "uncertain", "{uncertain}");
    assert_eq!(uncertain["start"], "starting", "{uncertain}");
    assert_eq!(uncertain["reason"], "host_adapter_missing", "{uncertain}");
    assert_eq!(missing["uncertain"], 1);
    assert_eq!(missing["pending_manual"], 0);
    let action = uncertain["action"].as_str().unwrap();
    assert!(action.contains("formation-host-codex"), "{action}");
    assert!(
        action.contains("formation group start g-23 --seat scribe-lt"),
        "{action}"
    );
    assert!(!action.contains("mail join"), "{action}");
    assert_eq!(
        stored_start(&stored_starts(&home.path()), "scribe-lt")
            .token
            .as_deref(),
        Some(pending_token.as_str())
    );
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "scribe-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    restore_codex();
    let reconciled = home.start_as(None, &["--seat", "scribe-lt"]);
    let entry = pickup(&reconciled, "scribe-lt");
    assert_eq!(entry["outcome"], "reconciled", "{entry}");
    assert_eq!(entry["session_id"], "codex-scribe-lt-1");
    assert_eq!(home.requests("start", "scribe-lt").len(), 1);

    // 3. After an uncertain replacement of a bound seat, removing the adapter keeps both
    // pickup (previously `joined`) and `--replace` (previously `manual`) explicitly uncertain
    // with the pending token intact.
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(pickup(&started, "orbit-lt")["outcome"], "launched");
    home.steer("orbit-lt.fail", "");
    let failed = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&failed, "orbit-lt")["outcome"], "uncertain");
    let replace_token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    std::fs::remove_file(&codex_bin).unwrap();

    for (extra, expected_cmd) in [
        (
            vec!["--seat", "orbit-lt"],
            "formation group start g-23 --seat orbit-lt",
        ),
        (
            vec!["--seat", "orbit-lt", "--replace", "--generation", "1"],
            "formation group start g-23 --seat orbit-lt --replace \
             --generation 1",
        ),
    ] {
        let retry = home.start_as(None, &extra);
        let entry = pickup(&retry, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{extra:?}: {entry}");
        assert_eq!(entry["start"], "starting", "{extra:?}: {entry}");
        assert_eq!(
            entry["reason"], "host_adapter_missing",
            "{extra:?}: {entry}"
        );
        assert_eq!(retry["uncertain"], 1, "{extra:?}");
        assert_eq!(retry["pending_manual"], 0, "{extra:?}");
        let action = entry["action"].as_str().unwrap();
        assert!(action.contains("formation-host-codex"), "{action}");
        assert!(action.contains(expected_cmd), "{action}");
        assert!(!action.contains("mail join"), "{action}");
        assert_eq!(
            stored_start(&stored_starts(&home.path()), "orbit-lt")
                .token
                .as_deref(),
            Some(replace_token.as_str()),
            "{extra:?}"
        );
    }
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    restore_codex();
    let before = home.ledger().len();
    let replaced = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let entry = pickup(&replaced, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(entry["generation"], 2);
    assert_eq!(entry["replaced_session"], "codex-orbit-lt-1");
    let ledger = home.ledger();
    let ops: Vec<&str> = ledger[before..]
        .iter()
        .map(|line| line.split('|').next().unwrap())
        .filter(|op| matches!(*op, "status" | "start"))
        .collect();
    assert_eq!(ops, ["status", "start"]);
}

#[test]
fn wrong_providers_unavailable_models_and_unverified_sessions_never_claim_an_online_seat() {
    let home = Home::new();
    home.open_staffed();
    home.steer(
        "orbit-lt.reply",
        r#"{"session_id":"claude-orbit","provider":"claude","model":"sol","effort":"high"}"#,
    );
    home.steer(
        "formation-lt.reply",
        r#"{"refused":"model_unavailable","message":"opus is not enabled"}"#,
    );
    home.steer(
        "scribe-lt.reply",
        r#"{"session_id":"codex-scribe","provider":"codex","model":"terra","effort":"medium"}"#,
    );
    home.steer(
        "canon-lt.reply",
        r#"{"session_id":"not a session id","provider":"claude","model":"sonnet"}"#,
    );
    home.steer(
        "orbit-sgt-1.reply",
        &format!(r#"{{"session_id":"{OPENING}","provider":"codex"}}"#),
    );
    home.steer("0-maj-architecture.fail", "");

    let report = home.start();
    for (seat, reason) in [
        ("orbit-lt", "provider_mismatch"),
        ("formation-lt", "model_unavailable"),
        ("scribe-lt", "model_mismatch"),
        ("canon-lt", "unverified_session"),
        ("orbit-sgt-1", "session_conflict"),
    ] {
        let entry = pickup(&report, seat);
        assert_eq!(entry["outcome"], "failed", "{seat}: {entry}");
        assert_eq!(entry["start"], "failed", "{seat}");
        assert_eq!(entry["reason"], reason, "{seat}");
        assert_eq!(entry["session_id"], Value::Null, "{seat}");
        assert!(entry["action"].as_str().unwrap().contains(seat), "{seat}");
    }
    for seat in ["orbit-lt", "formation-lt", "scribe-lt"] {
        let action = pickup(&report, seat)["action"].as_str().unwrap().to_owned();
        assert!(action.contains("never substitutes"), "{seat}: {action}");
    }
    let uncertain = pickup(&report, "0-maj-architecture");
    assert_eq!(uncertain["outcome"], "uncertain");
    assert_eq!(uncertain["start"], "starting");
    assert_eq!(report["online"], 2);
    assert_eq!(report["failed"], 5);
    assert_eq!(report["uncertain"], 1);
    // The colonel keeps its own seat although a host named its session for another one.
    assert_eq!(pickup(&report, "0-colonel")["session_id"], OPENING);
    // Formation asked only for the planned models, and no failed seat holds a session.
    for line in home.requests("start", "formation-lt") {
        assert!(line.contains("|model=opus|"), "{line}");
    }
    let store = HomeStore::open(&home.path()).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    for seat in [
        "orbit-lt",
        "formation-lt",
        "scribe-lt",
        "canon-lt",
        "orbit-sgt-1",
    ] {
        assert_eq!(group.seats().get(seat).unwrap(), None, "{seat}");
    }
    drop(group);
    drop(snapshot);

    // An unverified session can join a failed seat by hand, but the host does not recognize it,
    // so it never becomes the online occupant.
    home.join("orbit-lt", "intruder");
    let rechecked = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&rechecked, "orbit-lt");
    assert_eq!(entry["outcome"], "failed");
    assert_eq!(entry["reason"], "unverified_session");
    assert_eq!(entry["session_id"], Value::Null);
    assert_eq!(
        seat_json(&home.open("opening-1", &staffed_plan()), "orbit-lt")["start"],
        "joined"
    );

    // With the host fixed, a retry reconciles the uncertain major by its token before
    // relaunching it, and starts only the seats that failed.
    for name in [
        "orbit-lt.reply",
        "formation-lt.reply",
        "scribe-lt.reply",
        "canon-lt.reply",
        "orbit-sgt-1.reply",
    ] {
        home.unsteer(name);
    }
    let before = home.ledger().len();
    let fixed = home.start_as(None, &["--seat", "0-maj-architecture"]);
    assert_eq!(pickup(&fixed, "0-maj-architecture")["outcome"], "launched");
    let tail: Vec<&str> = home.ledger()[before..]
        .iter()
        .map(|line| line.split('|').next().unwrap())
        .map(|op| match op {
            "status" => "status",
            "start" => "start",
            _ => "other",
        })
        .collect::<Vec<_>>()
        .into_iter()
        .filter(|op| *op != "other")
        .collect();
    assert_eq!(tail, ["status", "start"]);
    let healed = home.start();
    assert_eq!(healed["online"], 7);
    // The hand-joined intruder still holds orbit-lt; only a handoff replaces it.
    assert_eq!(pickup(&healed, "orbit-lt")["outcome"], "failed");
    for seat in ["formation-lt", "scribe-lt", "canon-lt", "orbit-sgt-1"] {
        let entry = pickup(&healed, seat);
        assert_eq!(entry["outcome"], "launched", "{seat}: {entry}");
        assert_eq!(
            entry["host_model"],
            pickup(&healed, seat)["model"],
            "{seat}"
        );
    }
}

#[test]
fn an_authenticated_handoff_replaces_the_colonel_and_fences_stale_writers_launches_and_hooks() {
    let home = Home::new();
    home.open_staffed();
    home.steer("codex.rename-unsupported", "");
    home.steer("0-maj-architecture.headless", "");
    let opened = home.start();
    assert_eq!(opened["online"], 8);
    // Each codex seat's unavailable rename is reported once; the headless major needs no title.
    let notices = opened["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 3, "{notices:?}");
    for seat in ["orbit-lt", "orbit-sgt-1", "scribe-lt"] {
        assert_eq!(
            pickup(&opened, seat)["title_state"],
            "unavailable",
            "{seat}"
        );
        assert!(
            notices
                .iter()
                .any(|notice| notice.as_str().unwrap().contains(seat))
        );
    }
    let major = pickup(&opened, "0-maj-architecture");
    assert_eq!(major["headless"], true);
    assert_eq!(major["title"], Value::Null);
    assert!(home.requests("rename", "0-maj-architecture").is_empty());
    let colonel = pickup(&opened, "0-colonel");
    assert_eq!(colonel["title_state"], "renamed");
    assert_eq!(colonel["title"], "[g-23] 0-colonel: hq");

    // A refreshed brief title keeps exactly one group prefix, and no notice repeats.
    home.ok(
        &[
            "roster",
            "update",
            "0-colonel",
            "--group",
            "g-23",
            "--title",
            "[g-23] [g-23] 0-colonel: orbit, formation, scribe, canon",
            "--json",
        ],
        b"",
    );
    let refreshed = home.start();
    assert_eq!(refreshed["notices"], json!([]));
    let title = "[g-23] 0-colonel: orbit, formation, scribe, canon";
    assert_eq!(pickup(&refreshed, "0-colonel")["title"], title);
    assert_eq!(home.requests("rename", "orbit-lt").len(), 1);
    let renames = home.requests("rename", "0-colonel");
    assert_eq!(renames.len(), 2);
    assert!(
        renames[1].ends_with(&format!("|title={title}")),
        "{renames:?}"
    );

    // Only the seat's own session, the colonel or the general hands a seat off.
    home.refused_as(
        Some("codex-orbit-lt-1"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-colonel",
            "--replace",
            "--generation",
            "1",
        ],
        b"",
        "handoff_unauthorized",
    );
    home.refused_as(
        Some(OPENING),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-colonel",
            "--replace",
            "--generation",
            "2",
        ],
        b"",
        "stale_seat_generation",
    );
    let replaced = home.start_as(
        Some(OPENING),
        &["--seat", "0-colonel", "--replace", "--generation", "1"],
    );
    let successor = pickup(&replaced, "0-colonel");
    assert_eq!(successor["outcome"], "launched");
    assert_eq!(successor["session_id"], "claude-0-colonel-1");
    assert_eq!(successor["replaced_session"], OPENING);
    assert_eq!(successor["generation"], 2);
    assert_eq!(successor["title"], title);
    assert_eq!(home.requests("rename", "0-colonel").len(), 3);

    // The replaced session can no longer write, deliver or take the seat back.
    home.refused_as(
        Some(OPENING),
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--title",
            "stale",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    let out = home.run_as(
        Some(OPENING),
        &[
            "mail", "send", "orbit-lt", "--id", "stale-1", "--body", "hi", "--json",
        ],
        b"",
    );
    assert!(!out.status.success(), "{out:?}");
    home.refused_as(
        Some(OPENING),
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    home.ok_as(
        Some("codex-orbit-lt-1"),
        &[
            "mail",
            "send",
            "0-colonel",
            "--id",
            "after-1",
            "--body",
            "status?",
            "--json",
        ],
        b"",
    );
    assert!(!home.hook_delivers(OPENING));
    assert!(home.hook_delivers("claude-0-colonel-1"));

    // The seat and its history remain.
    let store = HomeStore::open(&home.path()).unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
        let history = group.seats().history("0-colonel").unwrap();
        let occupants: Vec<Option<&str>> = history
            .iter()
            .map(|entry| entry.session_id.as_ref().map(SessionId::as_str))
            .collect();
        assert_eq!(occupants, [Some(OPENING), Some("claude-0-colonel-1")]);
        assert!(
            group
                .roster()
                .seats()
                .unwrap()
                .iter()
                .any(|seat| seat.name == "0-colonel")
        );
    }
    // A lieutenant handoff by the general keeps the same worktree. Its first launch fails before
    // any session exists; the retry reconciles that start by its token and relaunches.
    home.steer("orbit-lt.fail", "");
    let failed = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&failed, "orbit-lt")["outcome"], "uncertain");
    let stale_token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    // The next launch reaches the host, which starts a session, and then Formation dies.
    home.steer("orbit-lt.kill", "");
    let replace = [
        "group",
        "start",
        "g-23",
        "--seat",
        "orbit-lt",
        "--replace",
        "--generation",
        "1",
    ];
    let out = home.run(&replace, b"");
    assert!(!out.status.success(), "{out:?}");
    // Repeating the handoff reconciles the interrupted launch instead of starting another.
    let lieutenant = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let entry = pickup(&lieutenant, "orbit-lt");
    assert_eq!(entry["outcome"], "reconciled");
    assert_eq!(entry["session_id"], "codex-orbit-lt-3");
    assert_eq!(entry["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(entry["generation"], 2);
    let launches = home.requests("start", "orbit-lt");
    assert_eq!(launches.len(), 3, "{launches:#?}");
    for line in launches {
        assert!(line.contains("|workspace=orbit|"), "{line}");
    }
    // A late reply to the superseded first launch cannot take the seat from the successor.
    let id = GroupId::try_new("g-23").unwrap();
    let late = SessionId::try_new("codex-orbit-lt-9").unwrap();
    let error = store
        .write_group(&id, |tx| {
            tx.confirm_start(&ConfirmSeatStart {
                seat: "orbit-lt",
                token: &stale_token,
                session: &late,
                provider: "codex",
                model: Some("sol"),
                effort: Some("high"),
                headless: false,
                at: 0,
            })
        })
        .unwrap_err();
    assert_eq!(error.code(), "stale_seat_start");
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        let holder = seat.session_id.as_ref().map(SessionId::as_str);
        assert_eq!(holder, Some("codex-orbit-lt-3"));
        assert_eq!(seat.generation, 2);
    }
    home.refused_as(
        Some("codex-orbit-lt-1"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    assert!(!home.hook_delivers("codex-orbit-lt-1"));
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn a_title_changed_during_its_rename_stays_pending_until_a_later_rename_acknowledges_it() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    // The rename hook edits the live title while the rename request is in flight; the host
    // then acknowledges that request, which carried the previous title.
    let rename_hook = format!(
        "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --title '[g-23] orbit-lt: renamed' --json >/dev/null\n"
    );
    home.steer("orbit-lt.rename-hook", &rename_hook);
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&started, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(entry["title_state"], "renamed", "{entry}");
    let renames = home.requests("rename", "orbit-lt");
    assert_eq!(renames.len(), 1, "{renames:?}");
    let sent = renames[0].rsplit("|title=").next().unwrap();
    assert_ne!(sent, "[g-23] orbit-lt: renamed", "{renames:?}");
    // The acknowledgement records the title actually sent, not the later live title.
    assert_eq!(entry["title"], sent, "{entry}");

    // The next run still owes the current title a rename; the run after that owes none.
    let refreshed = home.start_as(None, &["--seat", "orbit-lt"]);
    let refreshed_entry = pickup(&refreshed, "orbit-lt");
    assert_eq!(refreshed_entry["outcome"], "online", "{refreshed_entry}");
    assert_eq!(
        refreshed_entry["title"], "[g-23] orbit-lt: renamed",
        "{refreshed_entry}"
    );
    let renames = home.requests("rename", "orbit-lt");
    assert_eq!(renames.len(), 2, "{renames:?}");
    assert!(
        renames[1].ends_with("|title=[g-23] orbit-lt: renamed"),
        "{renames:?}"
    );
    home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(home.requests("rename", "orbit-lt").len(), 2);
    // An unsupported reply instead owes the user the current title, exactly once.
    let home = Home::new();
    home.open_staffed();
    home.steer("orbit-lt.rename-hook", &rename_hook);
    home.steer("codex.rename-unsupported", "");
    let unsupported = home.start_as(None, &["--seat", "orbit-lt"]);
    let notices = unsupported["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0]
            .as_str()
            .unwrap()
            .contains("[g-23] orbit-lt: renamed"),
        "{notices:?}"
    );
    let retry = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(retry["notices"], json!([]));
}

#[test]
fn pickup_and_replacement_read_identity_and_generation_from_the_database_not_from_paths() {
    let home = Home::new();
    home.open_staffed();
    home.start();
    home.assert_no_pointer_or_lock_files();
    // Decoy seat folders and a session pointer name an intruder as the colonel.
    let seats = home
        .path()
        .join("groups")
        .join("g-23")
        .join("seats")
        .join("0-colonel");
    std::fs::create_dir_all(&seats).unwrap();
    std::fs::write(seats.join("session"), "intruder\n").unwrap();
    std::fs::write(seats.join("generation"), "7\n").unwrap();
    let pointers = home.path().join("sessions");
    std::fs::create_dir_all(&pointers).unwrap();
    std::fs::set_permissions(&pointers, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(pointers.join("intruder"), "g-23\n").unwrap();
    std::fs::set_permissions(
        pointers.join("intruder"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();

    home.refused_as(
        Some("intruder"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-colonel",
            "--replace",
            "--generation",
            "7",
        ],
        b"",
        "unauthorized_session",
    );
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    let report = home.start_as(Some(OPENING), &["--seat", "0-colonel"]);
    assert_eq!(pickup(&report, "0-colonel")["outcome"], "online");
    assert_eq!(pickup(&report, "0-colonel")["generation"], 1);
    // With the decoys removed the replacement still needs nothing on disk.
    std::fs::remove_dir_all(home.path().join("groups")).unwrap();
    std::fs::remove_dir_all(&pointers).unwrap();
    let replaced = home.start_as(
        Some(OPENING),
        &["--seat", "0-colonel", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&replaced, "0-colonel")["generation"], 2);
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn case_distinct_start_locks_remain_independent_after_filesystem_case_folding() {
    let home = Home::new();
    home.open_staffed();
    let store = HomeStore::open(&home.path()).unwrap();
    let group = GroupId::try_new("g-23").unwrap();
    let other = GroupId::try_new("G-23").unwrap();
    store
        .hold_seat_start(&group, "orbit-lt", || {
            store.hold_seat_start(&other, "orbit-lt", || Ok(()))?;
            store.hold_seat_start(&group, "Orbit-lt", || Ok(()))?;
            let overlap = home.start_as(None, &["--seat", "orbit-lt"]);
            assert_eq!(pickup(&overlap, "orbit-lt")["reason"], "start_in_flight");
            Ok(())
        })
        .unwrap();
    // Check folded names on case-sensitive CI too.
    let starts = home.path().join("starts");
    let mut paths = std::collections::BTreeSet::new();
    for group in std::fs::read_dir(starts).unwrap() {
        for seat in std::fs::read_dir(group.unwrap().path()).unwrap() {
            paths.insert(seat.unwrap().path().to_string_lossy().to_ascii_lowercase());
        }
    }
    assert_eq!(paths.len(), 3, "{paths:?}");
}

#[test]
fn overlapping_runs_send_one_launch_per_seat_and_keep_the_in_flight_token() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    // While the first run's launch of orbit-lt is in flight, other runs pick up and replace the
    // same seat and pick up another one.
    let out = home.root.path();
    for (phase, generation, pickup_file, replace_file) in [
        ("hook", 0, "pickup", "replace"),
        ("rename-hook", 1, "online", "handoff"),
    ] {
        let mut hook = String::from(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n",
        );
        let replacement = format!("--seat orbit-lt --replace --generation {generation}");
        let mut requests = vec![
            (pickup_file, "--seat orbit-lt"),
            (replace_file, replacement.as_str()),
        ];
        if phase == "hook" {
            requests.push(("other", "--seat formation-lt"));
        }
        for (name, args) in requests {
            hook.push_str(&format!(
                "'{bin}' group start g-23 {args} --json > '{}/{name}.json'\n",
                out.display()
            ));
        }
        home.steer(&format!("orbit-lt.{phase}"), &hook);
    }
    let first = home.start_as(None, &["--seat", "orbit-lt"]);
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(out.join(name)).unwrap()).unwrap()
    };
    for (name, overlapping) in [
        ("pickup.json", read("pickup.json")),
        ("replace.json", read("replace.json")),
    ] {
        let entry = pickup(&overlapping, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{name}: {entry}");
        assert_eq!(entry["start"], "starting", "{name}: {entry}");
        assert_eq!(entry["reason"], "start_in_flight", "{name}: {entry}");
        let action = entry["action"].as_str().unwrap();
        assert!(action.contains("orbit-lt.lock"), "{name}: {action}");
        assert!(
            action.contains("group start g-23 --seat orbit-lt"),
            "{name}: {action}"
        );
        assert_eq!(overlapping["uncertain"], 1, "{name}");
    }
    assert_eq!(
        pickup(&read("other.json"), "formation-lt")["outcome"],
        "launched"
    );
    // Rename runs after binding, while the original start lock is still held.
    let online = read("online.json");
    let ordinary = pickup(&online, "orbit-lt");
    assert_eq!(ordinary["outcome"], "online");
    assert!(ordinary["reason"].is_null() && ordinary["action"].is_null());
    let handoff = read("handoff.json");
    let replacement = pickup(&handoff, "orbit-lt");
    assert_eq!(replacement["outcome"], "uncertain");
    assert_eq!(replacement["reason"], "start_in_flight");
    let advice = replacement["action"].as_str().unwrap();
    assert!(
        advice.contains("recheck the occupant generation"),
        "{advice}"
    );
    assert!(
        advice.contains("--seat orbit-lt --replace --generation <n>"),
        "{advice}"
    );
    // The first run's request kept its token, so its reply bound the seat.
    let entry = pickup(&first, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(entry["session_id"], "codex-orbit-lt-1");
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);
    let token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    assert!(home.fake_dir().join("sessions").join(token).is_file());
    let again = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(pickup(&again, "orbit-lt")["outcome"], "online");
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);

    // At the store, a new request supersedes an uncertain start only by naming its token.
    home.steer("scribe-lt.fail", "");
    let failed = home.start_as(None, &["--seat", "scribe-lt"]);
    assert_eq!(pickup(&failed, "scribe-lt")["start"], "starting");
    let pending = stored_start(&stored_starts(&home.path()), "scribe-lt")
        .token
        .clone()
        .unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let begin = |supersedes: Option<&str>| {
        store.write_group(&id, |tx| {
            tx.begin_start(&BeginSeatStart {
                seat: "scribe-lt",
                token: "overlapping",
                expected_generation: 0,
                replace: false,
                supersedes,
                at: 0,
            })
        })
    };
    for supersedes in [None, Some("another")] {
        let error = begin(supersedes).unwrap_err();
        assert_eq!(error.code(), "stale_seat_start", "{supersedes:?}");
    }
    let stored = stored_start(&stored_starts(&home.path()), "scribe-lt").clone();
    assert_eq!(stored.token.as_deref(), Some(pending.as_str()));
    let superseded = begin(Some(&pending)).unwrap();
    assert_eq!(superseded.token.as_deref(), Some("overlapping"));
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn overlapping_assignment_changes_fence_host_confirmations_without_blocking_unrelated_edits() {
    let bin = env!("CARGO_BIN_EXE_formation");

    // Helper: write a shell hook that runs inside the fake adapter's in-flight `start` request.
    let write_hook = |home: &Home, seat: &str, script: String| {
        home.steer(&format!("{seat}.hook"), &script);
    };

    // 1. Overlapping provider-only plan apply (`codex -> claude`) must not bind the Codex reply.
    let home = Home::new();
    home.open_staffed();
    let claude_plan = home.root.path().join("orbit-claude.json");
    std::fs::write(
        &claude_plan,
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units[1]["provider"] = json!("claude");
            units[1]["model"] = json!("sonnet");
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        }),
    )
    .unwrap();
    write_hook(
        &home,
        "orbit-lt",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n",
            claude_plan.display()
        ),
    );
    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&report, "orbit-lt");
    assert_eq!(entry["outcome"], "failed", "{entry}");
    assert_eq!(entry["start"], "failed", "{entry}");
    assert_eq!(entry["reason"], "assignment_changed", "{entry}");
    assert_eq!(entry["session_id"], Value::Null, "{entry}");
    assert_eq!(entry["host_provider"], Value::Null, "{entry}");
    let shown = home.ok(
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(shown["provider"], "claude");
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("orbit-lt").unwrap(), None);
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Failed);
        assert_eq!(start.session_id, None);
        assert_eq!(start.host_provider, None);
    }
    // Follow-up pickup starts the new provider cleanly instead of staying stuck.
    let healed = home.start_as(None, &["--seat", "orbit-lt"]);
    let healed_entry = pickup(&healed, "orbit-lt");
    assert_eq!(healed_entry["outcome"], "launched", "{healed_entry}");
    assert_eq!(healed_entry["host_provider"], "claude");
    assert_eq!(healed_entry["host_model"], "sonnet");

    // 2. Overlapping ABA provider change (`codex -> claude -> codex`) also fences the old reply.
    let home = Home::new();
    home.open_staffed();
    let plan_claude = home.root.path().join("aba-claude.json");
    let plan_codex = home.root.path().join("aba-codex.json");
    let make_plan = |provider: &str| {
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units[1]["provider"] = json!(provider);
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        })
    };
    std::fs::write(&plan_claude, make_plan("claude")).unwrap();
    std::fs::write(&plan_codex, make_plan("codex")).unwrap();
    write_hook(
        &home,
        "orbit-lt",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n\
             '{bin}' group apply g-23 --revision 2 --confirm --json \
               < '{}' >/dev/null\n",
            plan_claude.display(),
            plan_codex.display()
        ),
    );
    let aba = home.start_as(None, &["--seat", "orbit-lt"]);
    let aba_entry = pickup(&aba, "orbit-lt");
    assert_eq!(aba_entry["outcome"], "failed", "{aba_entry}");
    assert_eq!(aba_entry["reason"], "assignment_changed", "{aba_entry}");
    assert_eq!(aba_entry["session_id"], Value::Null, "{aba_entry}");
    let aba_retry = home.start_as(None, &["--seat", "orbit-lt"]);
    let aba_retry_entry = pickup(&aba_retry, "orbit-lt");
    assert_eq!(aba_retry_entry["outcome"], "launched", "{aba_retry_entry}");
    assert_eq!(aba_retry_entry["host_provider"], "codex");

    // 3. Overlapping removal of an unbound seat during its start request cannot bind it.
    let home = Home::new();
    home.open_staffed();
    let without_squad = home.root.path().join("without-orbit-squad.json");
    std::fs::write(
        &without_squad,
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units.remove(1);
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        }),
    )
    .unwrap();
    write_hook(
        &home,
        "orbit-sgt-1",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n",
            without_squad.display()
        ),
    );
    let removed = home.start_as(None, &["--seat", "orbit-sgt-1"]);
    let removed_entry = pickup(&removed, "orbit-sgt-1");
    assert_eq!(removed_entry["outcome"], "failed", "{removed_entry}");
    assert_eq!(
        removed_entry["reason"], "assignment_changed",
        "{removed_entry}"
    );
    assert_eq!(removed_entry["session_id"], Value::Null, "{removed_entry}");
    let store = HomeStore::open(&home.path()).unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("orbit-sgt-1").unwrap(), None);
        assert_eq!(
            stored_start(&group.seat_starts().unwrap(), "orbit-sgt-1").state,
            SeatStartState::Failed
        );
    }

    // 4. Unrelated overlapping edits (another seat changed, group title, own seat title) do not
    // invalidate the in-flight request.
    let home = Home::new();
    home.open_staffed();
    let unrelated_plan = home.root.path().join("scribe-changed.json");
    std::fs::write(
        &unrelated_plan,
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units[3]["provider"] = json!("claude");
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        }),
    )
    .unwrap();
    write_hook(
        &home,
        "orbit-lt",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n\
             '{bin}' group update g-23 --revision 2 --title 'renamed' --json \
               >/dev/null\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --title '[g-23] orbit-lt: renamed' --json >/dev/null\n",
            unrelated_plan.display()
        ),
    );
    let unrelated = home.start_as(None, &["--seat", "orbit-lt"]);
    let ok_entry = pickup(&unrelated, "orbit-lt");
    assert_eq!(ok_entry["outcome"], "launched", "{ok_entry}");
    assert_eq!(ok_entry["host_provider"], "codex");
    assert_eq!(ok_entry["session_id"], "codex-orbit-lt-1");
}

#[test]
fn failed_host_handoff_keeps_verified_occupant_fenced_against_other_joins() {
    let home = Home::new();
    home.open_staffed();
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    let online = pickup(&started, "orbit-lt");
    assert_eq!(online["outcome"], "launched", "{online}");
    assert_eq!(online["session_id"], "codex-orbit-lt-1");
    assert_eq!(online["generation"], 1);

    // The host refuses an authorized replacement, leaving the verified session bound.
    home.steer(
        "orbit-lt.reply",
        r#"{"refused":"capacity","message":"full"}"#,
    );
    let refused = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let failed = pickup(&refused, "orbit-lt");
    assert_eq!(failed["outcome"], "failed", "{failed}");
    assert_eq!(failed["start"], "failed", "{failed}");
    assert_eq!(failed["reason"], "capacity", "{failed}");
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Failed);
        assert_eq!(
            start.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(start.generation, Some(1));
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }

    // Another session or an unbound join cannot take the seat outside replacement.
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    home.refused_as(
        None,
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    home.ok_as(
        Some(OPENING),
        &[
            "mail",
            "send",
            "orbit-lt",
            "--id",
            "check-1",
            "--body",
            "still there?",
            "--json",
        ],
        b"",
    );
    assert!(home.hook_delivers("codex-orbit-lt-1"));
    assert!(!home.hook_delivers("intruder"));

    // The current verified occupant can still re-join idempotently without bumping generation.
    let rejoined = home.ok_as(
        Some("codex-orbit-lt-1"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(rejoined["generation"], 1);
    assert_eq!(rejoined["replaced_session"], Value::Null);
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }

    // Actually unoccupied seats remain joinable, both planned and after a failed initial start.
    home.steer(
        "canon-lt.reply",
        r#"{"refused":"capacity","message":"full"}"#,
    );
    let canon_failed = home.start_as(None, &["--seat", "canon-lt"]);
    assert_eq!(pickup(&canon_failed, "canon-lt")["start"], "failed");
    assert_eq!(pickup(&canon_failed, "canon-lt")["session_id"], Value::Null);
    let canon_joined = home.ok_as(
        Some("manual-canon"),
        &["mail", "join", "canon-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(canon_joined["generation"], 1);
    let formation_joined = home.ok_as(
        Some("manual-formation"),
        &["mail", "join", "formation-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(formation_joined["generation"], 1);

    // An explicit authenticated manual handoff still releases the seat for a replacement join.
    std::fs::remove_file(home.root.bin().join("formation-host-codex")).unwrap();
    let manual = home.start_as(
        Some(OPENING),
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let released = pickup(&manual, "orbit-lt");
    assert_eq!(released["outcome"], "manual", "{released}");
    assert_eq!(released["start"], "planned", "{released}");
    let replaced = home.ok_as(
        Some("manual-replacement"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(replaced["generation"], 2);
    assert_eq!(replaced["replaced_session"], "codex-orbit-lt-1");
    home.ok_as(
        Some(OPENING),
        &[
            "mail", "send", "orbit-lt", "--id", "check-2", "--body", "welcome", "--json",
        ],
        b"",
    );
    assert!(!home.hook_delivers("codex-orbit-lt-1"));
    assert!(home.hook_delivers("manual-replacement"));
}

#[test]
fn pickup_and_replacement_honor_effective_roster_assignment_and_refuse_unusable_edits() {
    let home = Home::new();
    home.open_staffed();

    // Edit model, effort and workspace on a planned seat and confirm via `roster show`.
    home.ok(
        &[
            "roster",
            "update",
            "orbit-lt",
            "--group",
            "g-23",
            "--model",
            "terra",
            "--effort",
            "low",
            "--workspace",
            "dashboard",
            "--json",
        ],
        b"",
    );
    let shown = home.ok(
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(shown["model"], "terra");
    assert_eq!(shown["effort"], "low");
    assert_eq!(shown["workspace"], "dashboard");
    assert_eq!(shown["workspaces"], json!(["dashboard"]));

    // Pickup honors the edited model, effort and workspace.
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    let launched = pickup(&started, "orbit-lt");
    assert_eq!(launched["outcome"], "launched", "{launched}");
    assert_eq!(launched["model"], "terra");
    assert_eq!(launched["effort"], "low");
    assert_eq!(launched["host_model"], "terra");
    assert_eq!(launched["host_effort"], "low");
    assert_eq!(launched["generation"], 1);
    let first_start = home.requests("start", "orbit-lt");
    assert_eq!(first_start.len(), 1, "{first_start:?}");
    assert!(
        first_start[0].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{first_start:?}"
    );

    // A reply matching only the stale opening plan model is refused.
    home.steer(
        "orbit-lt.reply",
        r#"{"session_id":"codex-old","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let mismatched = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let mismatch = pickup(&mismatched, "orbit-lt");
    assert_eq!(mismatch["outcome"], "failed", "{mismatch}");
    assert_eq!(mismatch["reason"], "model_mismatch", "{mismatch}");
    let action = mismatch["action"].as_str().unwrap();
    assert!(action.contains("terra"), "{mismatch}");
    assert!(
        action.contains("roster update orbit-lt --group g-23 --model"),
        "{mismatch}"
    );
    home.unsteer("orbit-lt.reply");

    // A replacement must fail when its verified reply is still the current occupant.
    home.steer(
        "orbit-lt.reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"terra","effort":"low"}"#,
    );
    let unchanged = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let not_replaced = pickup(&unchanged, "orbit-lt");
    assert_eq!(not_replaced["outcome"], "failed", "{not_replaced}");
    assert_eq!(not_replaced["reason"], "replacement_not_distinct");
    assert_eq!(not_replaced["replaced_session"], Value::Null);
    assert!(
        not_replaced["action"]
            .as_str()
            .unwrap()
            .contains("distinct verified successor session"),
        "{not_replaced}"
    );
    let id = GroupId::try_new("g-23").unwrap();
    let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
    let unchanged_seat = snapshot
        .group(&id)
        .unwrap()
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap();
    assert_eq!(
        unchanged_seat.session_id.as_ref().map(SessionId::as_str),
        Some("codex-orbit-lt-1")
    );
    assert_eq!(unchanged_seat.generation, 1);
    home.unsteer("orbit-lt.reply");

    // Edit again with multiple workspaces and verify replacement honors the primary workspace.
    home.ok(
        &[
            "roster",
            "update",
            "orbit-lt",
            "--group",
            "g-23",
            "--model",
            "nebula",
            "--effort",
            "max",
            "--workspace",
            "canon",
            "--workspace",
            "dashboard",
            "--json",
        ],
        b"",
    );
    let replaced_shown = home.ok(
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(replaced_shown["model"], "nebula");
    assert_eq!(replaced_shown["effort"], "max");
    assert_eq!(replaced_shown["workspace"], "canon");
    assert_eq!(replaced_shown["workspaces"], json!(["canon", "dashboard"]));

    let replaced = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let successor = pickup(&replaced, "orbit-lt");
    assert_eq!(successor["outcome"], "launched", "{successor}");
    assert_eq!(successor["model"], "nebula");
    assert_eq!(successor["effort"], "max");
    assert_eq!(successor["host_model"], "nebula");
    assert_eq!(successor["host_effort"], "max");
    assert_eq!(successor["generation"], 2);
    assert_eq!(successor["replaced_session"], "codex-orbit-lt-1");
    let orbit_starts = home.requests("start", "orbit-lt");
    assert_eq!(orbit_starts.len(), 4, "{orbit_starts:?}");
    assert!(
        orbit_starts[3].contains("|model=nebula|effort=max|workspace=canon|"),
        "{orbit_starts:?}"
    );

    // Clearing model, effort and workspace omits those flags and drops the old plan constraints.
    home.ok(
        &[
            "roster",
            "update",
            "scribe-lt",
            "--group",
            "g-23",
            "--clear-model",
            "--clear-effort",
            "--clear-workspace",
            "--json",
        ],
        b"",
    );
    let cleared_shown = home.ok(
        &["roster", "show", "scribe-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(cleared_shown["model"], Value::Null);
    assert_eq!(cleared_shown["effort"], Value::Null);
    assert_eq!(cleared_shown["workspace"], Value::Null);
    assert_eq!(cleared_shown["workspaces"], json!([]));

    let cleared = home.start_as(None, &["--seat", "scribe-lt"]);
    let cleared_entry = pickup(&cleared, "scribe-lt");
    assert_eq!(cleared_entry["outcome"], "launched", "{cleared_entry}");
    assert_eq!(cleared_entry["model"], Value::Null);
    assert_eq!(cleared_entry["effort"], Value::Null);
    let scribe_starts = home.requests("start", "scribe-lt");
    assert_eq!(scribe_starts.len(), 1, "{scribe_starts:?}");
    assert!(
        scribe_starts[0].contains("|model=|effort=|workspace=|"),
        "{scribe_starts:?}"
    );

    // Unusable roster assignments refuse before invoking the host adapter.
    let assert_refused_actionable = |args: &[&str], expected_fragment: &str| {
        let out = home.run(args, b"");
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "invalid_seat_assignment", "{args:?}: {err}");
        let message = err["error"].as_str().unwrap();
        assert!(
            message.contains(expected_fragment),
            "{args:?}: expected {expected_fragment:?} in {message:?}"
        );
    };

    home.sql(
        "UPDATE group_roster_seat SET model = '   '
          WHERE group_id = 'g-23' AND name = 'formation-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "formation-lt", "--json"],
        "roster update formation-lt",
    );
    assert!(home.requests("start", "formation-lt").is_empty());

    home.sql(
        "UPDATE group_roster_seat SET model = 'opus', workspace = 'bad workspace'
          WHERE group_id = 'g-23' AND name = 'formation-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "formation-lt", "--json"],
        "workspace",
    );
    assert!(home.requests("start", "formation-lt").is_empty());

    home.sql(
        "UPDATE group_roster_seat SET workspace = 'formation', role = 'sergeant'
          WHERE group_id = 'g-23' AND name = 'formation-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "formation-lt", "--json"],
        "plan rank `lieutenant`",
    );
    assert!(home.requests("start", "formation-lt").is_empty());

    home.sql(
        "DELETE FROM group_roster_seat_workspace
          WHERE group_id = 'g-23' AND seat = 'canon-lt';
         DELETE FROM group_roster_seat
          WHERE group_id = 'g-23' AND name = 'canon-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "canon-lt", "--json"],
        "roster show canon-lt",
    );
    assert!(home.requests("start", "canon-lt").is_empty());

    // Replacement also refuses when the current roster assignment is unusable.
    home.sql(
        "UPDATE group_roster_seat SET effort = 'bad' || char(10) || 'effort'
          WHERE group_id = 'g-23' AND name = 'orbit-lt';",
    );
    assert_refused_actionable(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "2",
            "--json",
        ],
        "effort",
    );
    assert_eq!(home.requests("start", "orbit-lt").len(), 4);
}

#[test]
fn joined_seat_reconciliation_accepts_its_current_session() {
    let home = Home::new();
    home.open_staffed();
    home.join("orbit-lt", "joined-orbit-lt");
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"joined-orbit-lt","provider":"codex","model":"sol","effort":"high"}"#,
    );

    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    let reconciled = pickup(&report, "orbit-lt");
    assert_eq!(reconciled["outcome"], "reconciled", "{reconciled}");
    assert_eq!(reconciled["session_id"], "joined-orbit-lt");
    assert_eq!(reconciled["generation"], 1);
    assert_eq!(reconciled["start"], "online");
    assert!(home.requests("start", "orbit-lt").is_empty());
}

#[test]
fn an_interrupted_check_of_a_hand_joined_seat_never_starts_a_second_session() {
    for recognized in [true, false] {
        let home = Home::new();
        home.open_staffed();
        home.join("orbit-lt", "hand-joined");
        if recognized {
            // The host knows this session by its ID only: it started nothing under any token.
            std::fs::write(
                home.fake_dir().join("sessions/hand-joined"),
                r#"{"session_id":"hand-joined","provider":"codex","model":"sol","effort":"high"}"#,
            )
            .unwrap();
        }
        // Formation dies inside the status check, before it can record the reply.
        home.steer("orbit-lt.status-kill", "");
        let out = home.run(
            &["group", "start", "g-23", "--seat", "orbit-lt", "--json"],
            b"",
        );
        assert!(!out.status.success(), "{out:?}");
        let starts = stored_starts(&home.path());
        assert_eq!(
            stored_start(&starts, "orbit-lt").state,
            SeatStartState::Starting
        );

        let retried = home.start_as(None, &["--seat", "orbit-lt"]);
        let entry = pickup(&retried, "orbit-lt");
        let (outcome, reason) = if recognized {
            ("reconciled", Value::Null)
        } else {
            ("failed", json!("unverified_session"))
        };
        assert_eq!(entry["outcome"], outcome, "{entry}");
        assert_eq!(entry["reason"], reason, "{entry}");
        assert_eq!(entry["replaced_session"], Value::Null, "{entry}");
        assert!(home.requests("start", "orbit-lt").is_empty());
        let bound = HomeStore::open(&home.path())
            .unwrap()
            .read()
            .unwrap()
            .group(&GroupId::try_new("g-23").unwrap())
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            bound.session_id.as_ref().map(SessionId::as_str),
            Some("hand-joined")
        );
        assert_eq!(bound.generation, 1);

        // An authorized handoff still replaces the joined session.
        let replaced = home.start_as(
            None,
            &["--seat", "orbit-lt", "--replace", "--generation", "1"],
        );
        let entry = pickup(&replaced, "orbit-lt");
        assert_eq!(entry["outcome"], "launched", "{entry}");
        assert_eq!(entry["replaced_session"], "hand-joined", "{entry}");
        assert_eq!(entry["generation"], 2, "{entry}");
    }
}

#[test]
fn plain_pickup_resuming_saved_replacement_requires_distinct_successor() {
    let home = Home::new();
    home.open_staffed();
    let id = GroupId::try_new("g-23").unwrap();

    // Launch the incumbent at generation 1.
    let initial = home.start_as(None, &["--seat", "orbit-lt"]);
    let launched = pickup(&initial, "orbit-lt");
    assert_eq!(launched["outcome"], "launched", "{launched}");
    assert_eq!(launched["session_id"], "codex-orbit-lt-1");
    assert_eq!(launched["generation"], 1);

    // 1. An uncertain replacement resumed by plain `group start` rejects a status reply naming
    // the incumbent without completing the handoff or changing occupant/generation.
    home.steer("orbit-lt.fail", "");
    let uncertain = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&uncertain, "orbit-lt")["outcome"], "uncertain");
    assert!(stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);

    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let plain_incumbent = home.start_as(None, &["--seat", "orbit-lt"]);
    let rejected = pickup(&plain_incumbent, "orbit-lt");
    assert_eq!(rejected["outcome"], "failed", "{rejected}");
    assert_eq!(rejected["start"], "failed", "{rejected}");
    assert_eq!(rejected["reason"], "replacement_not_distinct", "{rejected}");
    assert_eq!(rejected["replaced_session"], Value::Null, "{rejected}");
    assert_eq!(rejected["session_id"], Value::Null, "{rejected}");
    assert!(
        rejected["action"]
            .as_str()
            .unwrap()
            .contains("distinct verified successor session"),
        "{rejected}"
    );
    assert!(!stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        let seat = snapshot
            .group(&id)
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }
    // The incumbent remains protected against an unauthorized join after the failed replacement.
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );

    // 2. A saved replacement resumed by plain `group start` completes when status reports a
    // distinct verified successor, without launching another start.
    home.unsteer("orbit-lt.status-reply");
    home.steer("orbit-lt.fail", "");
    let uncertain_distinct = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(
        pickup(&uncertain_distinct, "orbit-lt")["outcome"],
        "uncertain"
    );
    assert!(stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);
    let starts_before = home.requests("start", "orbit-lt").len();

    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let plain_distinct = home.start_as(None, &["--seat", "orbit-lt"]);
    let completed = pickup(&plain_distinct, "orbit-lt");
    assert_eq!(completed["outcome"], "reconciled", "{completed}");
    assert_eq!(completed["start"], "online", "{completed}");
    assert_eq!(completed["session_id"], "codex-orbit-lt-successor");
    assert_eq!(completed["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(completed["generation"], 2);
    assert_eq!(home.requests("start", "orbit-lt").len(), starts_before);
    assert!(!stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);

    // 3. A saved replacement whose status reports no session fails cleanly under plain
    // `group start` instead of downgrading to a non-replacement launch.
    home.unsteer("orbit-lt.status-reply");
    home.steer("orbit-lt.fail", "");
    let uncertain_none = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "2"],
    );
    assert_eq!(pickup(&uncertain_none, "orbit-lt")["outcome"], "uncertain");
    let starts_before_none = home.requests("start", "orbit-lt").len();

    home.steer("orbit-lt.status-reply", r#"{"session_id":null}"#);
    let plain_none = home.start_as(None, &["--seat", "orbit-lt"]);
    let not_started = pickup(&plain_none, "orbit-lt");
    assert_eq!(not_started["outcome"], "failed", "{not_started}");
    assert_eq!(not_started["start"], "failed", "{not_started}");
    assert_eq!(
        not_started["reason"], "replacement_not_started",
        "{not_started}"
    );
    assert_eq!(not_started["replaced_session"], Value::Null);
    assert!(
        not_started["action"]
            .as_str()
            .unwrap()
            .contains("--replace --generation 2"),
        "{not_started}"
    );
    assert_eq!(home.requests("start", "orbit-lt").len(), starts_before_none);
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        let seat = snapshot
            .group(&id)
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-successor")
        );
        assert_eq!(seat.generation, 2);
    }

    // 4. Ordinary verification after the failed replacement still accepts the current incumbent.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let re_verified = home.start_as(None, &["--seat", "orbit-lt"]);
    let ok = pickup(&re_verified, "orbit-lt");
    assert_eq!(ok["outcome"], "reconciled", "{ok}");
    assert_eq!(ok["start"], "online", "{ok}");
    assert_eq!(ok["session_id"], "codex-orbit-lt-successor");
    assert_eq!(ok["generation"], 2);
    assert_eq!(ok["replaced_session"], Value::Null);
}

#[test]
fn schema_9_pending_replacement_preserves_incumbent_and_recovers_conservatively() {
    let id = GroupId::try_new("g-23").unwrap();

    // 1. Simulate a schema-9 pending replacement for an online seat: drop `replacing` and
    // rewind `user_version` to 9 while keeping the pending token and expected generation intact.
    let home = Home::new();
    home.open_staffed();
    let initial = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(
        pickup(&initial, "orbit-lt")["session_id"],
        "codex-orbit-lt-1"
    );
    assert_eq!(pickup(&initial, "orbit-lt")["generation"], 1);

    home.steer("orbit-lt.fail", "");
    let uncertain = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&uncertain, "orbit-lt")["outcome"], "uncertain");
    let pending_token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();

    home.sql(
        "ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         DROP TABLE group_duty_event;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         PRAGMA user_version = 9;",
    );
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        assert_eq!(snapshot.info().unwrap().schema_version, 9);
        let start = snapshot
            .group(&id)
            .unwrap()
            .seat_starts()
            .unwrap()
            .into_iter()
            .find(|start| start.seat == "orbit-lt")
            .unwrap();
        assert_eq!(start.state, SeatStartState::Starting);
        assert!(start.replacing);
        assert_eq!(start.reason.as_deref(), Some("replacement_intent_unknown"));
    }

    // Plain `group start` receiving the incumbent upgrades to v11 without reporting a handoff,
    // clearing the pending request, or changing the incumbent/generation.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let first_plain = home.start_as(None, &["--seat", "orbit-lt"]);
    let first = pickup(&first_plain, "orbit-lt");
    assert_eq!(first["outcome"], "uncertain", "{first}");
    assert_eq!(first["start"], "starting", "{first}");
    assert_eq!(first["reason"], "replacement_intent_unknown", "{first}");
    assert_eq!(first["replaced_session"], Value::Null, "{first}");
    assert_eq!(first["session_id"], Value::Null, "{first}");
    assert_eq!(first["generation"], Value::Null, "{first}");
    let action = first["action"].as_str().unwrap();
    assert!(action.contains("ambiguous legacy state"), "{action}");
    assert!(action.contains("--replace --generation 1"), "{action}");
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        assert_eq!(snapshot.info().unwrap().schema_version, 17);
        let start = snapshot
            .group(&id)
            .unwrap()
            .seat_starts()
            .unwrap()
            .into_iter()
            .find(|start| start.seat == "orbit-lt")
            .unwrap();
        assert_eq!(start.state, SeatStartState::Starting);
        assert_eq!(start.token.as_deref(), Some(pending_token.as_str()));
        assert!(start.replacing);
        assert_eq!(start.reason.as_deref(), Some("replacement_intent_unknown"));
        let seat = snapshot
            .group(&id)
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }

    // A repeated plain `group start` still refuses to reconcile the incumbent silently.
    let second_plain = home.start_as(None, &["--seat", "orbit-lt"]);
    let second = pickup(&second_plain, "orbit-lt");
    assert_eq!(second["outcome"], "uncertain", "{second}");
    assert_eq!(second["reason"], "replacement_intent_unknown", "{second}");
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    // `NoSession` under plain `group start` stays uncertain instead of downgrading to launch.
    let starts_before = home.requests("start", "orbit-lt").len();
    home.steer("orbit-lt.status-reply", r#"{"session_id":null}"#);
    let no_session_plain = home.start_as(None, &["--seat", "orbit-lt"]);
    let no_session = pickup(&no_session_plain, "orbit-lt");
    assert_eq!(no_session["outcome"], "uncertain", "{no_session}");
    assert_eq!(no_session["start"], "starting", "{no_session}");
    assert_eq!(
        no_session["reason"], "replacement_intent_unknown",
        "{no_session}"
    );
    assert!(
        no_session["action"]
            .as_str()
            .unwrap()
            .contains("--replace --generation 1"),
        "{no_session}"
    );
    assert_eq!(home.requests("start", "orbit-lt").len(), starts_before);

    // Following the recovery instruction with `--replace --generation 1` rejects the incumbent,
    // clears the ambiguous marker, and lets a later plain `group start` reconcile it if intended.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let explicit = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let rejected = pickup(&explicit, "orbit-lt");
    assert_eq!(rejected["outcome"], "failed", "{rejected}");
    assert_eq!(rejected["reason"], "replacement_not_distinct", "{rejected}");
    let starts = stored_starts(&home.path());
    let cleared = stored_start(&starts, "orbit-lt");
    assert!(!cleared.replacing);
    assert_eq!(cleared.reason.as_deref(), Some("replacement_not_distinct"));
    let reconciled_after_reject = home.start_as(None, &["--seat", "orbit-lt"]);
    let back_online = pickup(&reconciled_after_reject, "orbit-lt");
    assert_eq!(back_online["outcome"], "reconciled", "{back_online}");
    assert_eq!(back_online["session_id"], "codex-orbit-lt-1");
    assert_eq!(back_online["generation"], 1);

    // 2. A distinct verified successor still reconciles from a schema-9 pending replacement, and
    // an ordinary non-replacement schema-9 pending start (expected_generation = 0) still
    // reconciles cleanly after upgrade.
    let home2 = Home::new();
    home2.open_staffed();
    let initial2 = home2.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(
        pickup(&initial2, "orbit-lt")["session_id"],
        "codex-orbit-lt-1"
    );
    home2.steer("orbit-lt.fail", "");
    assert_eq!(
        pickup(
            &home2.start_as(
                None,
                &["--seat", "orbit-lt", "--replace", "--generation", "1"]
            ),
            "orbit-lt"
        )["outcome"],
        "uncertain"
    );
    home2.steer("scribe-lt.fail", "");
    assert_eq!(
        pickup(&home2.start_as(None, &["--seat", "scribe-lt"]), "scribe-lt")["outcome"],
        "uncertain"
    );
    home2.sql(
        "ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         DROP TABLE group_duty_event;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         PRAGMA user_version = 9;",
    );

    home2.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    home2.steer(
        "scribe-lt.status-reply",
        r#"{"session_id":"codex-scribe-lt-1","provider":"codex","model":"sol","effort":"medium"}"#,
    );
    let resumed = home2.start_as(None, &["--seat", "orbit-lt", "--seat", "scribe-lt"]);
    let lt = pickup(&resumed, "orbit-lt");
    assert_eq!(lt["outcome"], "reconciled", "{lt}");
    assert_eq!(lt["start"], "online", "{lt}");
    assert_eq!(lt["session_id"], "codex-orbit-lt-successor");
    assert_eq!(lt["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(lt["generation"], 2);
    let scribe = pickup(&resumed, "scribe-lt");
    assert_eq!(scribe["outcome"], "reconciled", "{scribe}");
    assert_eq!(scribe["start"], "online", "{scribe}");
    assert_eq!(scribe["session_id"], "codex-scribe-lt-1");
    assert_eq!(scribe["generation"], 1);
    assert!(!stored_start(&stored_starts(&home2.path()), "orbit-lt").replacing);
    assert!(!stored_start(&stored_starts(&home2.path()), "scribe-lt").replacing);
}

#[test]
fn a_home_that_ran_the_first_schema_10_step_still_protects_a_pending_replacement() {
    let home = Home::new();
    home.open_staffed();
    for seat in ["orbit-lt", "formation-lt"] {
        let started = home.start_as(None, &["--seat", seat]);
        assert_eq!(pickup(&started, seat)["outcome"], "launched", "{started}");
        home.steer(&format!("{seat}.fail"), "");
        let args = ["--seat", seat, "--replace", "--generation", "1"];
        let pending = home.start_as(None, &args);
        assert_eq!(pickup(&pending, seat)["outcome"], "uncertain", "{pending}");
    }
    home.steer("scribe-lt.fail", "");
    let ordinary = home.start_as(None, &["--seat", "scribe-lt"]);
    assert_eq!(pickup(&ordinary, "scribe-lt")["outcome"], "uncertain");
    let token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone();

    // The first schema-10 step added `replacing` without marking orbit-lt's older request.
    // formation-lt's replacement was recorded afterwards, with explicit intent.
    home.sql(
        "ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         DROP TABLE group_duty_event;
         UPDATE group_seat_start SET replacing = 0, reason = NULL WHERE seat = 'orbit-lt';
         PRAGMA user_version = 10;",
    );
    let unmigrated = stored_starts(&home.path());
    assert!(stored_start(&unmigrated, "orbit-lt").replacing);
    assert_eq!(stored_start(&unmigrated, "formation-lt").reason, None);
    assert!(!stored_start(&unmigrated, "scribe-lt").replacing);

    // Plain retries reporting the incumbent keep the request and the occupant, before and after
    // the write that upgrades the home.
    let incumbent =
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#;
    home.steer("orbit-lt.status-reply", incumbent);
    for _ in 0..2 {
        let retry = home.start_as(None, &["--seat", "orbit-lt"]);
        let entry = pickup(&retry, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{entry}");
        assert_eq!(entry["reason"], "replacement_intent_unknown", "{entry}");
        assert_eq!(entry["replaced_session"], Value::Null, "{entry}");
        let starts = stored_starts(&home.path());
        assert_eq!(stored_start(&starts, "orbit-lt").token, token);
        let shown = home.ok(
            &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
            b"",
        );
        assert_eq!(shown["generation"], 1, "{shown}");
    }

    // Explicit intent and an ordinary first pickup behave as recorded.
    let others = home.start_as(None, &["--seat", "formation-lt", "--seat", "scribe-lt"]);
    let explicit = pickup(&others, "formation-lt");
    assert_eq!(explicit["reason"], "replacement_not_started", "{explicit}");
    assert_eq!(pickup(&others, "scribe-lt")["outcome"], "launched");

    // A distinct successor still completes the older request.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let completed = home.start_as(None, &["--seat", "orbit-lt"]);
    let successor = pickup(&completed, "orbit-lt");
    assert_eq!(successor["outcome"], "reconciled", "{successor}");
    assert_eq!(successor["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(successor["generation"], 2);
}

#[test]
fn overlapping_roster_updates_fence_in_flight_host_confirmations() {
    let bin = env!("CARGO_BIN_EXE_formation");

    // 1. Overlapping `roster update` changing model/effort/workspace fences the old reply.
    let home = Home::new();
    home.open_staffed();
    home.steer(
        "orbit-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --model terra --effort low --workspace dashboard --json >/dev/null\n"
        ),
    );
    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&report, "orbit-lt");
    assert_eq!(entry["outcome"], "failed", "{entry}");
    assert_eq!(entry["reason"], "assignment_changed", "{entry}");
    assert_eq!(entry["session_id"], Value::Null, "{entry}");
    let retry = home.start_as(None, &["--seat", "orbit-lt"]);
    let retried = pickup(&retry, "orbit-lt");
    assert_eq!(retried["outcome"], "launched", "{retried}");
    assert_eq!(retried["host_model"], "terra");
    assert_eq!(retried["host_effort"], "low");
    assert!(
        home.requests("start", "orbit-lt")[1]
            .contains("|model=terra|effort=low|workspace=dashboard|")
    );

    // 2. Overlapping ABA `roster update` (sol -> terra -> sol) also fences the old reply.
    home.steer(
        "scribe-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update scribe-lt --group g-23 \
               --model terra --json >/dev/null\n\
             '{bin}' roster update scribe-lt --group g-23 \
               --model sol --json >/dev/null\n"
        ),
    );
    let aba = home.start_as(None, &["--seat", "scribe-lt"]);
    let aba_entry = pickup(&aba, "scribe-lt");
    assert_eq!(aba_entry["outcome"], "failed", "{aba_entry}");
    assert_eq!(aba_entry["reason"], "assignment_changed", "{aba_entry}");
    assert_eq!(aba_entry["session_id"], Value::Null, "{aba_entry}");
    let aba_retry = home.start_as(None, &["--seat", "scribe-lt"]);
    let aba_retried = pickup(&aba_retry, "scribe-lt");
    assert_eq!(aba_retried["outcome"], "launched", "{aba_retried}");
    assert_eq!(aba_retried["host_model"], "sol");

    // 3. Unrelated roster edits (record, crew, secondary workspace) do not fence confirmation.
    home.steer(
        "formation-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update formation-lt --group g-23 \
               --record rec-1 --crew blue --workspace formation --workspace canon \
               --json >/dev/null\n"
        ),
    );
    let unrelated = home.start_as(None, &["--seat", "formation-lt"]);
    let ok_entry = pickup(&unrelated, "formation-lt");
    assert_eq!(ok_entry["outcome"], "launched", "{ok_entry}");
    assert_eq!(ok_entry["host_model"], "opus");
}

#[test]
fn first_seat_roster_edit_refreshes_or_refuses_later_seat_before_launch() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let db = home.path().join("formation.sqlite3");

    // 1. First seat edits a later seat's model, effort and primary workspace before returning;
    // out-of-order --seat flags still run and report in hierarchy order with the edited values.
    home.steer(
        "0-maj-architecture.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --model terra --effort low --workspace dashboard --workspace canon \
               --json >/dev/null\n"
        ),
    );
    let report = home.start_as(
        None,
        &["--seat", "orbit-lt", "--seat", "0-maj-architecture"],
    );
    let seat_order: Vec<&str> = report["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["seat"].as_str().unwrap())
        .collect();
    assert_eq!(seat_order, vec!["0-maj-architecture", "orbit-lt"]);
    assert_eq!(pickup(&report, "0-maj-architecture")["outcome"], "launched");
    let orbit = pickup(&report, "orbit-lt");
    assert_eq!(orbit["outcome"], "launched", "{orbit}");
    assert_eq!(orbit["model"], "terra");
    assert_eq!(orbit["effort"], "low");
    assert_eq!(orbit["host_model"], "terra");
    assert_eq!(orbit["host_effort"], "low");
    let orbit_starts = home.requests("start", "orbit-lt");
    assert_eq!(orbit_starts.len(), 1, "{orbit_starts:?}");
    assert!(
        orbit_starts[0].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{orbit_starts:?}"
    );

    // 2. First seat edits a later seat's roster into an unusable state before returning; the
    // run refuses before claiming or launching the later seat.
    home.steer(
        "formation-lt.hook",
        &format!(
            "python3 -c \"import sqlite3; \
             c = sqlite3.connect('{}'); \
             c.execute(\\\"UPDATE group_roster_seat SET model = '   ' \
               WHERE group_id = 'g-23' AND name = 'scribe-lt'\\\"); \
             c.commit(); c.close()\"\n",
            db.display()
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "formation-lt",
            "--seat",
            "scribe-lt",
            "--json",
        ],
        b"",
        "invalid_seat_assignment",
    );
    let starts = stored_starts(&home.path());
    assert_eq!(
        stored_start(&starts, "formation-lt").state,
        SeatStartState::Online
    );
    assert_eq!(
        stored_start(&starts, "scribe-lt").state,
        SeatStartState::Planned
    );
    assert!(home.requests("start", "scribe-lt").is_empty());

    // 3. Reconciling a starting seat refreshes its assignment atomically inside begin after a
    // status query commits a roster edit before returning no session.
    home.steer("canon-lt.fail", "");
    let uncertain = home.start_as(None, &["--seat", "canon-lt"]);
    assert_eq!(pickup(&uncertain, "canon-lt")["outcome"], "uncertain");
    home.steer(
        "canon-lt.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update canon-lt --group g-23 \
               --model terra --effort low --workspace dashboard --json >/dev/null\n"
        ),
    );
    home.steer("canon-lt.status-reply", r#"{"session_id":null}"#);
    let retried = home.start_as(None, &["--seat", "canon-lt"]);
    let canon = pickup(&retried, "canon-lt");
    assert_eq!(canon["outcome"], "launched", "{canon}");
    assert_eq!(canon["model"], "terra");
    assert_eq!(canon["effort"], "low");
    assert_eq!(canon["host_model"], "terra");
    assert_eq!(canon["host_effort"], "low");
    let canon_starts = home.requests("start", "canon-lt");
    assert_eq!(canon_starts.len(), 2, "{canon_starts:?}");
    assert!(
        canon_starts[1].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{canon_starts:?}"
    );

    // 4. First seat edits a later seat before claim, and the later seat's own adapter edits it
    // again while in flight: the launch uses the pre-claim edit and confirm still fences it.
    home.steer(
        "orbit-sgt-1.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update formation-sgt-1 --group g-23 \
               --model terra --effort low --workspace dashboard --json >/dev/null\n"
        ),
    );
    home.steer(
        "formation-sgt-1.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update formation-sgt-1 --group g-23 \
               --model nebula --json >/dev/null\n"
        ),
    );
    let fenced_batch = home.start_as(
        None,
        &["--seat", "formation-sgt-1", "--seat", "orbit-sgt-1"],
    );
    let fenced_order: Vec<&str> = fenced_batch["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["seat"].as_str().unwrap())
        .collect();
    assert_eq!(fenced_order, vec!["orbit-sgt-1", "formation-sgt-1"]);
    assert_eq!(pickup(&fenced_batch, "orbit-sgt-1")["outcome"], "launched");
    let fenced = pickup(&fenced_batch, "formation-sgt-1");
    assert_eq!(fenced["outcome"], "failed", "{fenced}");
    assert_eq!(fenced["reason"], "assignment_changed", "{fenced}");
    assert_eq!(fenced["session_id"], Value::Null, "{fenced}");
    let fenced_starts = home.requests("start", "formation-sgt-1");
    assert_eq!(fenced_starts.len(), 1, "{fenced_starts:?}");
    assert!(
        fenced_starts[0].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{fenced_starts:?}"
    );
}

#[test]
fn seat_retired_during_earlier_adapter_call_is_refused_before_launch() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();

    // 1. Make `canon-lt` fail pickup so its failed start row survives `roster retire`.
    home.steer(
        "canon-lt.reply",
        r#"{"refused":"capacity","message":"busy"}"#,
    );
    let initial = home.start_as(None, &["--seat", "canon-lt"]);
    assert_eq!(
        pickup(&initial, "canon-lt")["outcome"],
        "failed",
        "{initial}"
    );
    assert_eq!(pickup(&initial, "canon-lt")["start"], "failed", "{initial}");
    home.unsteer("canon-lt.reply");
    assert_eq!(home.requests("start", "canon-lt").len(), 1);
    let failed_before = stored_start(&stored_starts(&home.path()), "canon-lt").clone();
    assert_eq!(failed_before.state, SeatStartState::Failed);
    assert!(failed_before.session_id.is_none());

    // 2. Start `scribe-lt` and `canon-lt` in one batch; `scribe-lt` synchronously retires
    // `canon-lt` before replying. `canon-lt` must send no second start request, create no new
    // pending start and bind no session.
    home.steer(
        "scribe-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster retire canon-lt --group g-23 --confirm \
               --json >/dev/null\n"
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "scribe-lt",
            "--seat",
            "canon-lt",
            "--json",
        ],
        b"",
        "seat_retired",
    );
    assert_eq!(home.requests("start", "canon-lt").len(), 1);
    assert_eq!(home.requests("start", "scribe-lt").len(), 1);
    let starts = stored_starts(&home.path());
    let scribe = stored_start(&starts, "scribe-lt");
    assert_eq!(scribe.state, SeatStartState::Online);
    assert!(scribe.session_id.is_some());
    let canon = stored_start(&starts, "canon-lt");
    assert_eq!(canon.state, SeatStartState::Failed);
    assert_eq!(canon.token, failed_before.token);
    assert!(canon.session_id.is_none());
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let state = group.seats().get("canon-lt").unwrap().unwrap();
        assert!(state.retired_at.is_some());
        assert!(state.session_id.is_none());
    }

    // 3. Direct store-level `begin_start` also refuses the retired seat (plain or replace).
    for replace in [false, true] {
        let error = store
            .write_group(&id, |tx| {
                tx.begin_start(&BeginSeatStart {
                    seat: "canon-lt",
                    token: "retired-begin",
                    expected_generation: 0,
                    replace,
                    supersedes: None,
                    at: 1_700_000_000,
                })
            })
            .unwrap_err();
        assert_eq!(error.code(), "seat_retired", "replace={replace}: {error}");
    }
    let after_begin = stored_start(&stored_starts(&home.path()), "canon-lt").clone();
    assert_eq!(after_begin.state, SeatStartState::Failed);
    assert_eq!(after_begin.token, failed_before.token);
    assert!(after_begin.session_id.is_none());

    // 4. Retiring a seat from inside its own live run is refused: that run may still launch it.
    home.steer("formation-sgt-1.fail", "");
    let uncertain = home.start_as(None, &["--seat", "formation-sgt-1"]);
    assert_eq!(
        pickup(&uncertain, "formation-sgt-1")["outcome"],
        "uncertain",
        "{uncertain}"
    );
    let refusal = home.fake_dir().join("retire-refusal");
    home.steer(
        "formation-sgt-1.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster retire formation-sgt-1 --group g-23 --confirm \
               --json >/dev/null 2>'{}' || true\n",
            refusal.display()
        ),
    );
    home.steer("formation-sgt-1.status-reply", r#"{"session_id":null}"#);
    let continued = home.start_as(None, &["--seat", "formation-sgt-1"]);
    let error: Value = serde_json::from_slice(&std::fs::read(&refusal).unwrap()).unwrap();
    assert_eq!(error["code"], "start_in_flight", "{error}");
    assert_eq!(
        pickup(&continued, "formation-sgt-1")["outcome"],
        "launched",
        "{continued}"
    );

    // 5. An active target remains startable.
    let active = home.start_as(None, &["--seat", "orbit-lt"]);
    let orbit = pickup(&active, "orbit-lt");
    assert_eq!(orbit["outcome"], "launched", "{orbit}");
    assert!(orbit["session_id"].as_str().is_some(), "{orbit}");
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);
}

#[test]
fn a_seat_retired_mid_batch_is_skipped_and_later_seats_still_start() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    home.steer(
        "0-maj-architecture.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster retire orbit-sgt-1 --group g-23 --confirm \
               --json >/dev/null\n"
        ),
    );
    let report = home.start();
    let seats: Vec<&str> = report["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["seat"].as_str().unwrap())
        .collect();
    assert!(!seats.contains(&"orbit-sgt-1"), "{seats:?}");
    assert!(home.requests("start", "orbit-sgt-1").is_empty());
    assert_eq!(
        report["notices"],
        json!(["seat orbit-sgt-1 retired during this run and was skipped"])
    );
    // Seats after the retired one in hierarchy order are still picked up.
    for seat in ["formation-lt", "scribe-lt", "canon-lt", "formation-sgt-1"] {
        assert_eq!(pickup(&report, seat)["outcome"], "launched", "{report}");
    }
}

#[test]
fn a_reserved_host_start_blocks_retirement_until_its_run_ends() {
    let home = Home::new();
    home.open_staffed();
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let retire_seat = [
        "roster",
        "retire",
        "canon-lt",
        "--group",
        "g-23",
        "--confirm",
        "--json",
    ];
    let retire_unit = [
        "unit",
        "retire",
        "platoon",
        "canon",
        "--confirm",
        "--claims",
        "none",
        "--evidence",
        "verified-handoff",
        "--worktree",
        "none",
        "--helper-results",
        "none",
        "--group",
        "g-23",
        "--json",
    ];

    // Stand where a run stands after it commits the reservation and before it calls the host.
    store
        .hold_seat_start(&id, "canon-lt", || {
            store.write_group(&id, |tx| {
                tx.begin_start(&BeginSeatStart {
                    seat: "canon-lt",
                    token: "reserved",
                    expected_generation: 0,
                    replace: false,
                    supersedes: None,
                    at: 1_700_000_000,
                })
            })?;
            home.refused(&retire_seat, b"", "start_in_flight");
            home.refused(&retire_unit, b"", "start_in_flight");
            Ok(())
        })
        .unwrap();
    let reserved = stored_start(&stored_starts(&home.path()), "canon-lt").clone();
    assert_eq!(reserved.state, SeatStartState::Starting);
    assert_eq!(reserved.token.as_deref(), Some("reserved"));

    // The run is gone, so its leftover reservation no longer blocks retirement, and no later run
    // launches the retired seat.
    home.ok(&retire_seat, b"");
    let report = home.start();
    assert_eq!(pickup(&report, "orbit-lt")["outcome"], "launched");
    assert!(home.requests("start", "canon-lt").is_empty());
    assert!(home.requests("status", "canon-lt").is_empty());
}

#[test]
fn suspension_during_host_pickup_or_replacement_blocks_binding_and_recovers_on_resume() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let id = GroupId::try_new("g-23").unwrap();

    // 1. Suspension while an initial host start is in flight refuses binding and keeps the
    // starting token so resuming reconciles the already-launched session with no duplicate.
    home.steer(
        "orbit-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group update g-23 --revision 1 --suspend --json >/dev/null\n"
        ),
    );
    home.refused(
        &["group", "start", "g-23", "--seat", "orbit-lt", "--json"],
        b"",
        "group_state",
    );
    let store = HomeStore::open(&home.path()).unwrap();
    let pending_token = {
        let snapshot = store.read().unwrap();
        let launched = SessionId::try_new("codex-orbit-lt-1").unwrap();
        assert_eq!(snapshot.session_route(&launched).unwrap(), None);
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("orbit-lt").unwrap(), None);
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Starting);
        assert_eq!(start.session_id, None);
        assert!(start.token.is_some());
        start.token.unwrap()
    };
    // Direct store-level pickup mutations also refuse a suspended group.
    let begin_err = store
        .write_group(&id, |tx| {
            tx.begin_start(&BeginSeatStart {
                seat: "formation-lt",
                token: "suspended-begin",
                expected_generation: 0,
                replace: false,
                supersedes: None,
                at: 0,
            })
        })
        .unwrap_err();
    assert_eq!(begin_err.code(), "group_state");
    let confirm_err = store
        .write_group(&id, |tx| {
            let session = SessionId::try_new("codex-orbit-lt-1").unwrap();
            tx.confirm_start(&ConfirmSeatStart {
                seat: "orbit-lt",
                token: &pending_token,
                session: &session,
                provider: "codex",
                model: Some("sol"),
                effort: Some("high"),
                headless: false,
                at: 0,
            })
        })
        .unwrap_err();
    assert_eq!(confirm_err.code(), "group_state");

    // Resuming and rerunning reconciles the external session without starting a second one.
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
    let recovered = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&recovered, "orbit-lt");
    assert_eq!(entry["outcome"], "reconciled", "{entry}");
    assert_eq!(entry["session_id"], "codex-orbit-lt-1");
    assert_eq!(entry["generation"], 1);
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);

    // 2. Suspension while a replacement host start is in flight keeps the prior occupant bound
    // and preserves the replacement token for recovery after resume.
    home.steer(
        "orbit-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group update g-23 --revision 3 --suspend --json >/dev/null\n"
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "1",
            "--json",
        ],
        b"",
        "group_state",
    );
    {
        let snapshot = store.read().unwrap();
        let successor = SessionId::try_new("codex-orbit-lt-2").unwrap();
        assert_eq!(snapshot.session_route(&successor).unwrap(), None);
        let group = snapshot.group(&id).unwrap();
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        assert_eq!(seat.generation, 1);
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Starting);
        assert!(start.token.is_some());
        assert_eq!(start.expected_generation, Some(1));
    }
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "4",
            "--resume",
            "--json",
        ],
        b"",
    );
    let replaced = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let successor = pickup(&replaced, "orbit-lt");
    assert_eq!(successor["outcome"], "reconciled", "{successor}");
    assert_eq!(successor["session_id"], "codex-orbit-lt-2");
    assert_eq!(successor["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(successor["generation"], 2);
    assert_eq!(home.requests("start", "orbit-lt").len(), 2);

    // 3. Suspension between seats in a multi-seat run stops later seats before admission.
    home.steer(
        "0-maj-architecture.rename-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group update g-23 --revision 5 --suspend --json >/dev/null\n"
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-maj-architecture",
            "--seat",
            "formation-lt",
            "--json",
        ],
        b"",
        "group_state",
    );
    let starts = stored_starts(&home.path());
    assert_eq!(
        stored_start(&starts, "0-maj-architecture").state,
        SeatStartState::Online
    );
    assert_eq!(
        stored_start(&starts, "formation-lt").state,
        SeatStartState::Planned
    );
    assert!(home.requests("start", "formation-lt").is_empty());
}

#[test]
fn caller_authority_and_lifecycle_revalidate_across_multi_seat_runs_and_manual_replacement() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let id = GroupId::try_new("g-23").unwrap();
    let store = HomeStore::open(&home.path()).unwrap();

    // 1. Replacing the calling colonel mid-request refuses confirmation without binding the
    // seat, keeps the external start recoverable and never starts later seats in the run.
    home.steer(
        "0-maj-architecture.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group start g-23 --seat 0-colonel --replace \
               --generation 1 --json >/dev/null\n"
        ),
    );
    home.refused_as(
        Some(OPENING),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-maj-architecture",
            "--seat",
            "orbit-lt",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("0-maj-architecture").unwrap(), None);
        assert_eq!(group.seats().get("orbit-lt").unwrap(), None);
        let starts = group.seat_starts().unwrap();
        let major = stored_start(&starts, "0-maj-architecture");
        assert_eq!(major.state, SeatStartState::Starting);
        assert!(major.token.is_some());
        assert_eq!(
            stored_start(&starts, "orbit-lt").state,
            SeatStartState::Planned
        );
    }
    assert!(home.requests("start", "orbit-lt").is_empty());

    // The new colonel reconciles the interrupted seat without relaunching it and starts the rest.
    let resumed = home.start_as(
        Some("claude-0-colonel-1"),
        &["--seat", "0-maj-architecture", "--seat", "orbit-lt"],
    );
    let major = pickup(&resumed, "0-maj-architecture");
    assert_eq!(major["outcome"], "reconciled", "{major}");
    assert_eq!(major["session_id"], "claude-0-maj-architecture-1");
    assert_eq!(home.requests("start", "0-maj-architecture").len(), 1);
    let orbit = pickup(&resumed, "orbit-lt");
    assert_eq!(orbit["outcome"], "launched", "{orbit}");
    assert_eq!(orbit["session_id"], "codex-orbit-lt-1");

    // 2. Replacing the calling colonel between seats in a multi-seat run stops the next seat
    // before admission.
    home.steer(
        "formation-lt.rename-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group start g-23 --seat 0-colonel --replace \
               --generation 2 --json >/dev/null\n"
        ),
    );
    home.refused_as(
        Some("claude-0-colonel-1"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "formation-lt",
            "--seat",
            "scribe-lt",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    let starts = stored_starts(&home.path());
    assert_eq!(
        stored_start(&starts, "formation-lt").state,
        SeatStartState::Online
    );
    assert_eq!(
        stored_start(&starts, "scribe-lt").state,
        SeatStartState::Planned
    );
    assert!(home.requests("start", "scribe-lt").is_empty());

    // 3. Manual replacement revalidates both caller authority and active lifecycle in its write
    // transaction rather than releasing a verified occupant after state has moved on.
    home.steer("orbit-lt.fail", "");
    let uncertain = home.start_as(
        Some("claude-0-colonel-2"),
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&uncertain, "orbit-lt")["outcome"], "uncertain");
    let codex_bin = home.root.bin().join("formation-host-codex");
    let saved_codex = std::fs::read(&codex_bin).unwrap();

    // 3a. Caller loses colonel route before manual replacement commits.
    home.steer(
        "orbit-lt.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             rm -f '{}'\n\
             '{bin}' group start g-23 --seat 0-colonel --replace \
               --generation 3 --json >/dev/null\n",
            codex_bin.display()
        ),
    );
    home.refused_as(
        Some("claude-0-colonel-2"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "1",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    assert_eq!(
        stored_start(&stored_starts(&home.path()), "orbit-lt").state,
        SeatStartState::Starting
    );
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    // 3b. Group is suspended before manual replacement commits.
    std::fs::write(&codex_bin, &saved_codex).unwrap();
    std::fs::set_permissions(&codex_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    home.steer(
        "orbit-lt.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             rm -f '{}'\n\
             '{bin}' group update g-23 --revision 1 --suspend --json >/dev/null\n",
            codex_bin.display()
        ),
    );
    home.refused_as(
        Some("claude-0-colonel-3"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "1",
            "--json",
        ],
        b"",
        "group_state",
    );
    assert_eq!(
        stored_start(&stored_starts(&home.path()), "orbit-lt").state,
        SeatStartState::Starting
    );
}

#[test]
fn group_apply_syncs_updated_planned_units_and_enforces_in_unit_add() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "canon",
                "kind": "platoon",
                "parent": "tools",
                "repo": "canon",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "tools",
                "repo": "orbit",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "orbit-squad-1",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    // 1. Update provider, repo and commander_seat on unjoined planned platoon `orbit`.
    let updated = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "canon",
                "kind": "platoon",
                "parent": "tools",
                "repo": "canon",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "tools",
                "repo": "orbit-v2",
                "provider": "claude",
                "mode": "attack",
                "seat": "orbit-lead"
            },
            {
                "id": "orbit-squad-1",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-1"
            }
        ]
    }))
    .unwrap();

    // Preview must not mutate persisted group_unit rows.
    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &updated,
    );
    assert_eq!(preview["confirm_required"], true);
    let before = home.ok(&["unit", "show", "orbit", "--group", "g-23", "--json"], b"");
    assert_eq!(before["provider"], "codex");
    assert_eq!(before["parent"], "tools");
    assert_eq!(before["repo"], "orbit");
    assert_eq!(before["commander"], "orbit-lt");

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
        &updated,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 2);

    let orbit = home.ok(&["unit", "show", "orbit", "--group", "g-23", "--json"], b"");
    assert_eq!(orbit["provider"], "claude");
    assert_eq!(orbit["parent"], "tools");
    assert_eq!(orbit["repo"], "orbit-v2");
    assert_eq!(orbit["commander"], "orbit-lead");
    assert_eq!(orbit["mode"], "attack");

    let squad1 = home.ok(
        &["unit", "show", "orbit-squad-1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(squad1["provider"], "claude");
    assert_eq!(squad1["repo"], "orbit-v2");

    // unit add squad must enforce the updated provider, parent superior, repo and commander seat.
    home.refused(
        &[
            "unit",
            "add",
            "squad",
            "feat-wrong-provider",
            "--parent",
            "orbit",
            "--provider",
            "codex",
            "--via",
            "tools-capt",
            "--scope",
            "src/a",
            "--reason",
            "verify provider",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "mixed_platoon_provider",
    );
    home.refused(
        &[
            "unit",
            "add",
            "squad",
            "feat-wrong-via",
            "--parent",
            "orbit",
            "--provider",
            "claude",
            "--via",
            "0-colonel",
            "--scope",
            "src/a",
            "--reason",
            "verify superior",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "invalid_superior",
    );
    home.refused(
        &[
            "unit",
            "add",
            "squad",
            "feat-missing-via",
            "--parent",
            "orbit",
            "--provider",
            "claude",
            "--scope",
            "src/a",
            "--reason",
            "verify superior required",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "superior_required",
    );

    let added = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "feat-ok",
            "--parent",
            "orbit",
            "--provider",
            "claude",
            "--via",
            "tools-capt",
            "--scope",
            "src/a",
            "--reason",
            "verify updated fields",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added["provider"], "claude");
    assert_eq!(added["repo"], "orbit-v2");
    assert_eq!(added["via"], "tools-capt");
    assert_eq!(added["temporary"], false);
    assert_eq!(added["seats"][0]["reports_to"], "orbit-lead");

    // Plan edits must use the same handoff as the dedicated command even with identical seats.
    let mode_only = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "canon",
                "kind": "platoon",
                "parent": "tools",
                "repo": "canon",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "tools",
                "repo": "orbit-v2",
                "provider": "claude",
                "mode": "defend",
                "seat": "orbit-lead"
            },
            {
                "id": "orbit-squad-1",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-1"
            },
            {
                "id": "feat-ok",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-2"
            }
        ]
    }))
    .unwrap();
    let mut moved: Value = serde_json::from_slice(&mode_only).unwrap();
    moved["units"][3]["parent"] = json!("hq");
    moved["units"][3]["mode"] = json!("attack");
    let parent_only = serde_json::to_vec(&moved).unwrap();
    for proposal in [&mode_only, &parent_only] {
        let mut args = vec!["group", "apply", "g-23", "--revision", "3", "--json"];
        home.refused(&args, proposal, "handoff_required");
        args.push("--confirm");
        home.refused(&args, proposal, "handoff_required");
    }
    let unchanged = home.ok(&["unit", "show", "orbit", "--group", "g-23", "--json"], b"");
    assert_eq!(unchanged["mode"], "attack");
    assert_eq!(unchanged["parent"], "tools");

    let temp_squad = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "feat-temp",
            "--parent",
            "canon",
            "--via",
            "tools-capt",
            "--scope",
            "src/b",
            "--reason",
            "defend mode temp help",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(temp_squad["temporary"], true);
}

#[test]
fn group_apply_removes_unjoined_units_and_privates_without_ghost_blockers() {
    let home = Home::new();
    let full = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "p1",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p1",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "p1-s1",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-1",
                "privates": [{ "id": "p1-h1" }]
            },
            {
                "id": "p1-s2",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-2",
                "privates": [{ "id": "p1-h2" }]
            },
            {
                "id": "p2",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p2",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "p3",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p3",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "p4",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p4",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &full);

    // 1. Removing only a private helper commits cleanly and updates unit show.
    let drop_private = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "p1",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p1",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "p1-s1",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-1",
                "privates": []
            },
            {
                "id": "p1-s2",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-2",
                "privates": [{ "id": "p1-h2" }]
            },
            {
                "id": "p2",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p2",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "p3",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p3",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "p4",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p4",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let priv_preview = home.ok(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &drop_private,
    );
    assert_eq!(priv_preview["applied"], false);
    assert_eq!(priv_preview["confirm_required"], true);
    let priv_applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &drop_private,
    );
    assert_eq!(priv_applied["applied"], true);
    assert_eq!(priv_applied["revision"], 2);
    let s1 = home.ok(&["unit", "show", "p1-s1", "--group", "g-23", "--json"], b"");
    assert_eq!(s1["privates"], json!([]));
    assert_eq!(s1["member_count"], 1);

    // 2. Removing unjoined planned squad `p1-s2` (with private `p1-h2`) and platoon `p4`
    // clears them from unit list/show, unblocks retiring `p1`, and frees company_platoon_limit.
    let reduced = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "p1",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p1",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "p1-s1",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-1"
            },
            {
                "id": "p2",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p2",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "p3",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p3",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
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
        &reduced,
    );
    assert_eq!(removed["applied"], true);
    assert_eq!(removed["revision"], 3);
    assert_eq!(removed["removed"], json!(["p1-sgt-2", "p4-lt"]));

    let listed = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let ids: Vec<&str> = listed["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|unit| unit["id"].as_str().unwrap())
        .collect();
    assert!(
        !ids.contains(&"p1-s2"),
        "removed squad still listed: {ids:?}"
    );
    assert!(
        !ids.contains(&"p4"),
        "removed platoon still listed: {ids:?}"
    );

    home.refused(
        &["unit", "show", "p1-s2", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "p4", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );

    // Adding `p5` succeeds (count goes 3 -> 4), proving removed `p4` does not count against
    // company_platoon_limit.
    let added_p5 = home.ok(
        &[
            "unit",
            "add",
            "platoon",
            "p5",
            "--parent",
            "tools",
            "--via",
            "tools-capt",
            "--provider",
            "claude",
            "--mode",
            "defend",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added_p5["outcome"], "created");
    assert_eq!(added_p5["unit"], "p5");

    // Retiring attack platoon `p1` now succeeds (no ghost active squad `p1-s2`), freeing a slot.
    let retired = home.ok(
        &[
            "unit",
            "retire",
            "platoon",
            "p1",
            "--confirm",
            "--claims",
            "all claims handed to tools-capt",
            "--evidence",
            "verified-handoff",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no active helpers",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["unit"], "p1");
    assert_eq!(retired["retired_units"], json!(["p1-s1", "p1"]));

    // Reusing removed ID `p4` succeeds and does not hit unit_conflict.
    let readded = home.ok(
        &[
            "unit",
            "add",
            "platoon",
            "p4",
            "--parent",
            "tools",
            "--via",
            "tools-capt",
            "--provider",
            "claude",
            "--mode",
            "defend",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(readded["outcome"], "created");
    assert_eq!(readded["unit"], "p4");

    // A removed private helper ID can also be reused via unit add squad.
    let readded_squad = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "p1-s2",
            "--parent",
            "p2",
            "--via",
            "tools-capt",
            "--scope",
            "src/reused",
            "--reason",
            "reuse removed squad and private id",
            "--exit-condition",
            "done",
            "--private",
            "p1-h2",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(readded_squad["outcome"], "created");
    assert_eq!(readded_squad["unit"], "p1-s2");
    assert_eq!(readded_squad["privates"][0]["id"], "p1-h2");
}

#[test]
fn group_apply_preserves_retired_units_and_reconciled_privates() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    let retired = home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "alpha-s1",
            "--confirm",
            "--claims",
            "claims returned to alpha-lt",
            "--evidence",
            "handoff-1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "collected alpha-h1 summary",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["unit"], "alpha-s1");
    assert_eq!(retired["reconciled_privates"], json!(["alpha-h1"]));

    let before_retired = home.ok(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(before_retired["active"], false);
    assert_eq!(before_retired["privates"][0]["status"], "reconciled");
    assert_eq!(
        before_retired["privates"][0]["result_summary"],
        "collected alpha-h1 summary"
    );

    // 1. Unrelated group apply preserves retired unit and reconciled private untouched.
    let unrelated = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &unrelated,
    );
    assert_eq!(applied["applied"], true);
    let after_unrelated = home.ok(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(after_unrelated, before_retired);

    // 2. Re-introducing retired unit/private IDs in a plan with a fresh seat name must not
    // overwrite or reactivate them.
    let reintroduced = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-new"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let reapplied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "3",
            "--confirm",
            "--json",
        ],
        &reintroduced,
    );
    assert_eq!(reapplied["applied"], true);
    let after_reintro = home.ok(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(after_reintro["active"], false);
    assert_eq!(after_reintro["retired_at"], before_retired["retired_at"]);
    assert_eq!(after_reintro["commander"], before_retired["commander"]);
    assert_eq!(after_reintro["pickup"], before_retired["pickup"]);
    assert_eq!(after_reintro["privates"][0]["status"], "reconciled");
    assert_eq!(
        after_reintro["privates"][0]["result_summary"],
        "collected alpha-h1 summary"
    );
    assert_eq!(after_reintro["privates"][0]["squad"], "alpha-s1");
    let alpha_s2 = home.ok(
        &["unit", "show", "alpha-s2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(alpha_s2["privates"], json!([]));
}

#[test]
fn group_apply_refuses_moving_joined_seat_to_another_unit_and_allows_unjoined() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);
    home.join("alpha-lt", "sess-alpha-lt");
    home.join("alpha-sgt-1", "sess-alpha-sgt-1");

    // 1. Moving a joined sergeant to a new squad in the same platoon is refused on both preview
    // and confirm.
    let move_sgt_same_platoon = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &move_sgt_same_platoon,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &move_sgt_same_platoon,
        "membership_lifecycle",
    );

    // 2. Moving a joined sergeant to a new squad under another platoon is also refused.
    let move_sgt_other_platoon = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &move_sgt_other_platoon,
        "membership_lifecycle",
    );

    // 3. Moving a joined lieutenant from a removed platoon to a new platoon of the same rank is
    // refused on both preview and confirm.
    let move_lt = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "codex",
                "mode": "attack",
                "seat": "alpha-lt"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &move_lt,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &move_lt,
        "membership_lifecycle",
    );

    // No ghost or duplicate-commander units were created and revision stays 1.
    assert_eq!(home.show("g-23")["revision"], 1);
    let listed = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let ids: Vec<&str> = listed["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|unit| unit["id"].as_str().unwrap())
        .collect();
    assert!(!ids.contains(&"alpha-s2"), "{ids:?}");
    assert!(!ids.contains(&"beta-s1"), "{ids:?}");
    assert!(!ids.contains(&"gamma"), "{ids:?}");
    assert!(ids.contains(&"alpha"), "{ids:?}");
    assert!(ids.contains(&"alpha-s1"), "{ids:?}");

    // 4. Moving unjoined seats (delta-lt and delta-sgt-1) to new units of the same rank still
    // succeeds cleanly without leaving ghost units.
    let move_unjoined = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "claude",
                "mode": "attack",
                "seat": "delta-lt"
            },
            {
                "id": "delta-s2",
                "kind": "squad",
                "parent": "epsilon",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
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
        &move_unjoined,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 2);
    home.refused(
        &["unit", "show", "delta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "delta-s1", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    let epsilon = home.ok(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(epsilon["commander"], "delta-lt");
    let delta_s2 = home.ok(
        &["unit", "show", "delta-s2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(delta_s2["commander"], "delta-sgt-1");
    assert_eq!(delta_s2["parent"], "epsilon");
}

#[test]
fn group_apply_preserves_parent_of_retained_child_and_cleans_private_moved_to_retired_squad() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-1",
                "privates": [{ "id": "beta-h1" }]
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    let retired_beta_s1 = home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "beta-s1",
            "--confirm",
            "--claims",
            "claims handed to beta-lt",
            "--evidence",
            "handoff-beta-s1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "collected beta-h1",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired_beta_s1["unit"], "beta-s1");
    let beta_s1_before = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );

    // 1. Moving active private `alpha-h1` from removed active squad `alpha-s1` to retired squad
    // `beta-s1` while removing unjoined parent platoon `alpha` deletes `alpha-h1`, `alpha-s1`,
    // `alpha-s2`, and `alpha` without leaving an orphaned active squad or modifying `beta-s1`.
    let move_private_to_retired = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-new",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let applied_1 = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &move_private_to_retired,
    );
    assert_eq!(applied_1["applied"], true);
    assert_eq!(applied_1["revision"], 3);
    home.refused(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "alpha", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    let beta_s1_after = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1_after, beta_s1_before);

    // 2. Removing unjoined parent platoon `gamma` alongside an active child squad `gamma-extra`
    // whose own delete declines (reconciled private still referencing it) preserves `gamma` so
    // `gamma-extra` is never orphaned and can still retire. Removing unjoined parent platoon `beta`
    // while retired child `beta-s1` references it also preserves `beta`.
    let added_extra = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "gamma-extra",
            "--parent",
            "gamma",
            "--via",
            "0-colonel",
            "--scope",
            "src/extra",
            "--reason",
            "retained active child",
            "--exit-condition",
            "done",
            "--private",
            "gamma-h-extra",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added_extra["outcome"], "created");
    assert_eq!(added_extra["parent"], "gamma");
    home.sql(
        "UPDATE group_unit_private
            SET status = 'reconciled', reconciled_at = 1, result_summary = 'retained'
          WHERE group_id = 'g-23' AND private_id = 'gamma-h-extra';",
    );
    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();

    let remove_parents = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" }
        ]
    }))
    .unwrap();
    let applied_2 = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &remove_parents,
    );
    assert_eq!(applied_2["applied"], true);

    let gamma = home.ok(&["unit", "show", "gamma", "--group", "g-23", "--json"], b"");
    assert_eq!(gamma["active"], true);
    let gamma_extra = home.ok(
        &["unit", "show", "gamma-extra", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(gamma_extra["active"], true);
    assert_eq!(gamma_extra["parent"], "gamma");

    let retired_extra = home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "gamma-extra",
            "--confirm",
            "--claims",
            "claims returned to 0-colonel",
            "--evidence",
            "handoff-gamma-extra",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no helpers",
            "--pickup-by",
            "0-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired_extra["unit"], "gamma-extra");

    // Retired child `beta-s1` still resolves its parent `beta`, and unjoined `beta-s2` was removed.
    let beta = home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b"");
    assert_eq!(beta["active"], true);
    let beta_s1_final = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1_final["parent"], "beta");
    assert_eq!(beta_s1_final["active"], false);
    home.refused(
        &["unit", "show", "beta-s2", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
}

#[test]
fn group_apply_refuses_moving_unjoined_commander_from_retained_parent() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-1"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "beta-s1",
            "--confirm",
            "--claims",
            "claims returned to beta-lt",
            "--evidence",
            "handoff-beta-s1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no helpers",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.sql(
        "UPDATE group_unit_private
            SET status = 'reconciled', reconciled_at = 1, result_summary = 'retained'
          WHERE group_id = 'g-23' AND private_id = 'gamma-h1';",
    );

    let group_before = home.show("g-23");
    let units_before = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let rev = group_before["revision"].as_u64().unwrap().to_string();

    // 1. Removing `beta` (retained because retired `beta-s1` still points to it) and `beta-s2`
    // while moving unjoined `beta-lt` to new defend platoon `epsilon` is refused on preview and
    // confirm.
    let move_to_new = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_to_new,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_to_new,
        "membership_lifecycle",
    );

    // 2. Moving `beta-lt` onto an existing active platoon (`alpha`) is also refused.
    let move_to_existing = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_to_existing,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_to_existing,
        "membership_lifecycle",
    );

    // 3. Removing `gamma` whose child squad `gamma-s1` is retained by a reconciled private while
    // moving unjoined `gamma-lt` to new platoon `zeta` is refused on preview and confirm.
    let move_indirect_parent = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "zeta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "zeta",
                "provider": "claude",
                "mode": "defend",
                "seat": "gamma-lt"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_indirect_parent,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_indirect_parent,
        "membership_lifecycle",
    );

    // Refused previews and confirms leave the prior revision, plan digest, and unit state intact,
    // and retained child `beta-s1` still resolves parent `beta`.
    assert_eq!(home.show("g-23")["revision"], group_before["revision"]);
    assert_eq!(
        home.show("g-23")["plan_digest"],
        group_before["plan_digest"]
    );
    let units_after_refusal = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(units_after_refusal, units_before);
    let beta = home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b"");
    assert_eq!(beta["active"], true);
    assert_eq!(beta["commander"], "beta-lt");
    let beta_s1 = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1["active"], false);
    assert_eq!(beta_s1["parent"], "beta");
    home.refused(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "zeta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );

    // 4. An unjoined commander move with no retained parent (`delta-lt` from `delta` to
    // `delta-next`, and reparenting sole unjoined child `delta-s1` to `delta-next`) still succeeds.
    let move_unretained = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta-next",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta-next",
                "provider": "claude",
                "mode": "attack",
                "seat": "delta-lt"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta-next",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_unretained,
    );
    assert_eq!(preview["confirm_required"], true);
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_unretained,
    );
    assert_eq!(applied["applied"], true);
    home.refused(
        &["unit", "show", "delta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    let delta_next = home.ok(
        &["unit", "show", "delta-next", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(delta_next["active"], true);
    assert_eq!(delta_next["commander"], "delta-lt");
    let delta_s1 = home.ok(
        &["unit", "show", "delta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(delta_s1["active"], true);
    assert_eq!(delta_s1["parent"], "delta-next");
}

#[test]
fn group_apply_refuses_reusing_commander_from_previously_retained_parent() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-1"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "beta-s1",
            "--confirm",
            "--claims",
            "claims returned to beta-lt",
            "--evidence",
            "handoff-beta-s1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no helpers",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.sql(
        "UPDATE group_unit_private
            SET status = 'reconciled', reconciled_at = 1, result_summary = 'retained'
          WHERE group_id = 'g-23' AND private_id = 'gamma-h1';",
    );

    // First apply removes `beta`, `beta-s2`, `gamma`, and `gamma-s1` from the plan without
    // reassigning their unjoined commanders. `beta` stays active because retired `beta-s1`
    // points to it, and `gamma` stays active because `gamma-s1` has a reconciled private.
    let drop_retained = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let rev_before_drop = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    let dropped = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev_before_drop,
            "--confirm",
            "--json",
        ],
        &drop_retained,
    );
    assert_eq!(dropped["applied"], true);

    let group_before = home.show("g-23");
    let units_before = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let rev = group_before["revision"].as_u64().unwrap().to_string();
    let beta_before = home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b"");
    assert_eq!(beta_before["active"], true);
    assert_eq!(beta_before["commander"], "beta-lt");
    let gamma_before = home.ok(&["unit", "show", "gamma", "--group", "g-23", "--json"], b"");
    assert_eq!(gamma_before["active"], true);
    assert_eq!(gamma_before["commander"], "gamma-lt");
    let alpha_before = home.ok(&["unit", "show", "alpha", "--group", "g-23", "--json"], b"");
    assert_eq!(alpha_before["active"], true);
    assert_eq!(alpha_before["commander"], "alpha-lt");

    // 1. Reusing `beta-lt` on a new active unit (`epsilon`) is refused on preview and confirm.
    let reuse_on_new = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &reuse_on_new,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &reuse_on_new,
        "membership_lifecycle",
    );

    // 2. Reusing `beta-lt` on an existing active unit (`alpha`) is also refused.
    let reuse_on_existing = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &reuse_on_existing,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &reuse_on_existing,
        "membership_lifecycle",
    );

    // 3. Reusing `gamma-lt` from a previously retained indirect parent (`gamma`) is also refused.
    let reuse_indirect = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "zeta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "zeta",
                "provider": "claude",
                "mode": "defend",
                "seat": "gamma-lt"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &reuse_indirect,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &reuse_indirect,
        "membership_lifecycle",
    );

    // Refused previews and confirms leave the prior revision, plan digest, and unit state intact,
    // and retained children still resolve their parents.
    assert_eq!(home.show("g-23")["revision"], group_before["revision"]);
    assert_eq!(
        home.show("g-23")["plan_digest"],
        group_before["plan_digest"]
    );
    let units_after = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(units_after, units_before);
    assert_eq!(
        home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b""),
        beta_before
    );
    assert_eq!(
        home.ok(&["unit", "show", "gamma", "--group", "g-23", "--json"], b""),
        gamma_before
    );
    assert_eq!(
        home.ok(&["unit", "show", "alpha", "--group", "g-23", "--json"], b""),
        alpha_before
    );
    let beta_s1 = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1["active"], false);
    assert_eq!(beta_s1["parent"], "beta");
    let gamma_s1 = home.ok(
        &["unit", "show", "gamma-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(gamma_s1["active"], true);
    assert_eq!(gamma_s1["parent"], "gamma");
    home.refused(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "zeta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );

    // 4. Adding `epsilon` with a distinct commander seat still succeeds while keeping the retained
    // parents and children intact.
    let distinct_seat = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "codex",
                "mode": "defend",
                "seat": "epsilon-lt"
            }
        ]
    }))
    .unwrap();
    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &distinct_seat,
    );
    assert_eq!(preview["confirm_required"], true);
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &distinct_seat,
    );
    assert_eq!(applied["applied"], true);
    let epsilon = home.ok(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(epsilon["active"], true);
    assert_eq!(epsilon["commander"], "epsilon-lt");
    let beta_s1_after = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1_after["active"], false);
    assert_eq!(beta_s1_after["parent"], "beta");
}

#[test]
fn fresh_groups_close_with_cli_evidence_and_preserve_the_archive() {
    for incomplete in [None, Some("Follow up on missing duty and reports")] {
        let home = Home::new();
        home.write_duty(b"[duty.global]\n[duty.lieutenant]\nclosing=\"Verify results\"\n");
        let plan = edited(|plan| {
            plan["units"]
                .as_array_mut()
                .unwrap()
                .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
        });
        home.open("new-close-workflow", &plan);
        home.join("0-colonel", OPENING);
        home.join("orbit-lt", LIEUTENANT);
        let evidence = home.root.path().join("results.txt");
        std::fs::write(&evidence, b"Verified fixture evidence").unwrap();
        let evidence = evidence.to_str().unwrap();
        let mut required = Vec::new();
        if incomplete.is_none() {
            let mut duty = vec![
                "duty",
                "report",
                "orbit-lt",
                "--group",
                "g-23",
                "--phase",
                "closing",
                "--generation",
                "1",
                "--reason",
                "Results ready",
                "--json",
            ];
            duty.extend(["--evidence-file", evidence]);
            let mut handoff = duty.clone();
            handoff[1] = "handoff";
            handoff.extend(["--to", "0-colonel"]);
            let event = home.ok_as(Some(LIEUTENANT), &handoff, b"");
            assert!(event["artifact"].is_string());
            let result = home.ok_as(Some(LIEUTENANT), &duty, b"");
            let id = result["artifact"].as_str().unwrap();
            required.push(format!("g-23/{id}"));
            duty[1] = "verify";
            duty.truncate(duty.len() - 2);
            let verified = home.ok_as(Some(OPENING), &duty, b"");
            assert_eq!(verified["artifact"], id);
            let report = home.ok_as(
                Some(LIEUTENANT),
                &[
                    "group",
                    "handoff",
                    "g-23",
                    "--unit",
                    "orbit",
                    "--write",
                    "--revision",
                    "0",
                    "--evidence-file",
                    evidence,
                    "--json",
                ],
                b"Reviewed results",
            );
            let report_id = report["drafts"][0]["evidence"][0]["artifact"]
                .as_str()
                .unwrap();
            required.push(format!("g-23/{report_id}"));
            write_summary(&home, "0", &["orbit=1"]);
        }
        home.ok(
            &[
                "group",
                "update",
                "g-23",
                "--suspend",
                "--revision",
                "1",
                "--json",
            ],
            b"",
        );
        let mut inventory = json!({
            "admission_fence": {"id": "close-fence", "owner": "external-owner"},
            "reconciled": true, "active_writers": [],
            "evidence": required, "outstanding": [],
        });
        let path = home.root.path().join("close.json");
        let inventory_args = [
            "group",
            "close",
            "g-23",
            "--revision",
            "2",
            "--inventory-file",
            path.to_str().unwrap(),
        ];
        let save = |inventory: &Value| {
            write_inventory(&path, inventory);
            let mut args = inventory_args.to_vec();
            args.push("--json");
            home.ok_as(Some(OPENING), &args, b"")
        };
        let human_id = |session, args: &[&str]| {
            let mut command = home.command(Some(session));
            command.args(args).env("FORMATION_FORMAT", "human");
            let output = support::output_with_input(&mut command, home.root.path(), b"");
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8(output.stdout).unwrap();
            stdout
                .trim_end()
                .strip_prefix("saved ")
                .and_then(|line| line.strip_suffix(" at group revision 2"))
                .unwrap()
                .to_owned()
        };
        if incomplete.is_some() {
            let accept_args = |revision, item| {
                [
                    "group",
                    "handoff",
                    "g-23",
                    "--accept",
                    item,
                    "--group-revision",
                    revision,
                ]
            };
            let gap = "duty/orbit-lt/closing";
            let mut stale = accept_args("1", gap).to_vec();
            stale.push("--json");
            home.refused_as(Some(LIEUTENANT), &stale, b"", "group_close_refused");
            let accept = |session, item| {
                let mut args = accept_args("2", item).to_vec();
                args.push("--json");
                home.ok_as(Some(session), &args, b"")
            };
            let acceptance = accept(LIEUTENANT, gap);
            assert_eq!(
                human_id(LIEUTENANT, &accept_args("2", gap)),
                acceptance["reference"]
            );
            assert_eq!(accept(LIEUTENANT, gap), acceptance);
            let correct = |receipt: &Value| receipt["reference"].as_str().unwrap().to_owned();
            let wrong_author = accept(OPENING, gap);
            let wrong_gap = accept(LIEUTENANT, "another-gap");
            for wrong in [
                correct(&wrong_author),
                correct(&wrong_gap),
                format!("g-24/{}", acceptance["artifact_id"].as_str().unwrap()),
            ] {
                inventory["outstanding"] = json!([{
                    "item": gap, "successor": "orbit-lt", "next_action": "Verify candidate",
                    "acceptance": wrong,
                }]);
                let attempted = save(&inventory);
                let id = attempted["artifact_id"].as_str().unwrap();
                let output = home.run_as(Some(OPENING), &close_args(id, incomplete), b"");
                assert!(!output.status.success(), "{output:?}");
                assert!(String::from_utf8_lossy(&output.stderr).contains("successor acceptance"));
            }
            inventory["outstanding"] = json!(
                [
                    (gap, acceptance),
                    ("handoff/orbit", accept(LIEUTENANT, "handoff/orbit")),
                    ("handoff-summary", accept(LIEUTENANT, "handoff-summary")),
                ]
                .map(|(item, accepted)| json!({
                    "item": item, "successor": "orbit-lt", "next_action": "Verify candidate",
                    "acceptance": accepted["reference"],
                }))
            );
        }
        let saved = save(&inventory);
        assert_eq!(save(&inventory), saved);
        let human_inventory = human_id(OPENING, &inventory_args);
        assert_eq!(human_inventory, saved["artifact_id"]);
        let id = human_inventory.as_str();
        let error = close_without_checker(&home, id, incomplete).unwrap_err();
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("closer_confirmation"),
            "{error}"
        );
        let archived =
            close_with_port(&home, id, incomplete, "external-owner", true, i64::MAX).unwrap();
        let kind = if incomplete.is_some() {
            "incomplete"
        } else {
            "verified"
        };
        assert_eq!(archived["revision"], 3);
        assert_eq!(archived["closure"]["kind"], kind);
        for reference in required {
            assert!(
                archived["evidence"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(reference))
            );
        }
        assert_eq!(
            home.ok_as(Some(OPENING), &close_args(id, incomplete), b""),
            archived
        );

        let archive_args = ["group", "handoff", "g-23", "--unit", "orbit", "--json"];
        let mut archive = home.command(None);
        archive.args(archive_args);
        let output = support::on_terminal(archive);
        assert!(output.status.success(), "{}", output.stderr);
        let source_view: Value = serde_json::from_str(&output.stdout).unwrap();
        if incomplete.is_some() {
            assert!(source_view["gaps"].as_array().unwrap().iter().any(|gap| {
                gap["id"] == "duty/orbit-lt/closing" && gap["successor"] == "orbit-lt"
            }));
        }
        let opening_args = [
            "group",
            "add",
            "--attempt",
            "successor",
            "--scribe-id",
            "g-24",
            "--from",
            "g-23",
            "--json",
        ];
        let open_successor = || {
            let mut command = home.command(None);
            command.args(opening_args);
            let output = support::on_terminal_with_input(command, home.root.path(), &plan);
            assert!(output.status.success(), "{}", output.stderr);
            serde_json::from_str::<Value>(&output.stdout).unwrap()
        };
        let opening = open_successor();
        assert_eq!(opening["predecessor"]["group"], "g-23");
        assert_eq!(opening["predecessor"]["revision"], 3);
        assert_eq!(open_successor()["predecessor"], opening["predecessor"]);
        home.ok_as(
            Some("successor-session"),
            &["mail", "join", "orbit-lt", "--group", "g-24", "--json"],
            b"",
        );
        let successor_view = home.ok_as(Some("successor-session"), &archive_args, b"");
        assert_eq!(successor_view["revision"], 3);
        assert_eq!(
            successor_view["closure"]["kind"],
            source_view["closure"]["kind"]
        );
        if incomplete.is_some() {
            assert!(
                successor_view["gaps"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|gap| {
                        gap["id"] == "duty/orbit-lt/closing" && gap["successor"] == "orbit-lt"
                    })
            );
        } else {
            assert_eq!(
                successor_view["drafts"][0]["evidence"],
                source_view["drafts"][0]["evidence"]
            );
        }
    }
}

#[test]
fn refused_handoff_reports_publish_no_attachment_and_a_retry_reuses_it() {
    let home = Home::new();
    home.open("refused-report", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let attachment = home.root.path().join("results.txt");
    std::fs::write(&attachment, b"Verified fixture evidence").unwrap();
    let attachment = attachment.to_str().unwrap();
    let missing = home.root.path().join("absent.txt");
    let missing = missing.to_str().unwrap();
    // Resolves to the valid attachment, so only the traversal rule can refuse it.
    std::fs::create_dir(home.root.path().join("sub")).unwrap();
    let traversal = home.root.path().join("sub/../results.txt");
    let traversal = traversal.to_str().unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    let artifacts = || {
        let group = GroupId::try_new("g-23").unwrap();
        let snapshot = store.read().unwrap();
        snapshot.group(&group).unwrap().artifacts().list().unwrap()
    };
    let report = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "orbit",
        "--write",
        "--revision",
        "0",
        "--evidence-file",
        attachment,
        "--json",
    ];

    // Refusals known before storing leave nothing; later ones leave only an unpublished intent.
    for (extra, body, stored) in [
        (["--evidence", "g-23/a-999999"], "Results", 0),
        (["--review", "orbit"], "Results", 0),
        (["--evidence-file", attachment], "  \n", 1),
        (["--evidence-file", missing], "Results", 1),
        (["--evidence-file", traversal], "Results", 1),
        (["--review", "orbit=1"], "Results", 1),
    ] {
        let mut args = report.to_vec();
        args.extend(extra);
        let out = home.run_as(Some(LIEUTENANT), &args, body.as_bytes());
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let rows = artifacts();
        assert_eq!(rows.len(), stored, "{args:?}: {rows:?}");
        assert!(
            rows.iter().all(|row| row.status != ArtifactStatus::Ready),
            "{args:?}: {rows:?}"
        );
    }

    let filed = home.ok_as(Some(LIEUTENANT), &report, b"Results");
    let rows = artifacts();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].status, ArtifactStatus::Ready);
    assert_eq!(
        filed["drafts"][0]["evidence"],
        json!([{"group": "g-23", "artifact": rows[0].artifact_id.as_str()}])
    );
}

#[test]
fn group_close_checks_authority_leases_and_durable_evidence_before_a_retryable_archive() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    home.open("close-fixture", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let report = save_close_fixture(&home, "result", OPENING, 1, b"reviewed output");
    let evidence = format!("g-23/{}", report["artifact_id"].as_str().unwrap());
    let receipt = json!({
        "admission_fence": {"id":"close-fence", "owner":"external-owner"},
        "reconciled": true,
        "active_writers": [],
        "evidence": [],
        "outstanding": []
    });
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    let mut active_inventory = receipt.clone();
    active_inventory["active_writers"] = json!(["task-1"]);
    let writer = save_close_fixture(
        &home,
        "writers",
        OPENING,
        2,
        serde_json::to_string(&active_inventory).unwrap().as_bytes(),
    );
    let inventory = save_close_fixture(
        &home,
        "close",
        OPENING,
        2,
        serde_json::to_string(&receipt).unwrap().as_bytes(),
    );
    let key = inventory["artifact_id"].as_str().unwrap();
    let args = |key| {
        [
            "group",
            "close",
            "g-23",
            "--revision",
            "2",
            "--inventory",
            key,
            "--json",
        ]
    };
    home.refused(&args(key), b"", "close_confirmation_required");
    let mut close = args(key).to_vec();
    close.push("--confirm");
    home.refused_as(Some(LIEUTENANT), &close, b"", "colonel_required");
    let missing_report = home.run_as(Some(OPENING), &close, b"");
    assert!(!missing_report.status.success());
    assert!(String::from_utf8_lossy(&missing_report.stderr).contains("handoff/orbit"));
    write_report(&home, "orbit", LIEUTENANT, "0", Some(&evidence));
    for unit in ["formation", "scribe", "canon"] {
        let session = format!("{unit}-handoff-session");
        home.join(&format!("{unit}-lt"), &session);
        write_report(&home, unit, &session, "0", None);
    }
    let initial_summary = ["orbit=1", "formation=1", "scribe=1", "canon=1"];
    write_summary(&home, "0", &initial_summary);
    let denied = ["group", "handoff", "g-23", "--unit", "formation", "--json"];
    home.refused_as(Some(LIEUTENANT), &denied, b"", "group_handoff_refused");
    let denied_write = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "formation",
        "--write",
        "--revision",
        "1",
        "--json",
    ];
    home.refused_as(
        Some(LIEUTENANT),
        &denied_write,
        b"out of scope",
        "group_handoff_refused",
    );
    let stale_write = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "orbit",
        "--write",
        "--revision",
        "0",
        "--json",
    ];
    home.refused_as(
        Some(LIEUTENANT),
        &stale_write,
        b"stale edit",
        "stale_handoff_revision",
    );
    write_report(&home, "orbit", LIEUTENANT, "1", Some(&evidence));
    let stale = home.run_as(Some(OPENING), &close, b"");
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("handoff-review/orbit"));
    write_summary(
        &home,
        "1",
        &["orbit=2", "formation=1", "scribe=1", "canon=1"],
    );
    let mut active = args(writer["artifact_id"].as_str().unwrap()).to_vec();
    active.push("--confirm");
    home.refused_as(Some(OPENING), &active, b"", "group_close_refused");

    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let (reader, _) = store
        .write_group(&id, |tx| {
            tx.watch_reader().register("orbit-lt", 1234, 1, i64::MAX)
        })
        .unwrap();
    home.refused_as(Some(OPENING), &close, b"", "group_close_refused");
    store
        .write_group(&id, |tx| tx.watch_reader().leave(reader, 1))
        .unwrap();

    // Removing original scratch leaves verification possible. Removing the durable bytes
    // blocks close until the exact content is restored.
    let saved = home
        .path()
        .join("groups")
        .join("g-23")
        .join("artifacts")
        .join(report["artifact_id"].as_str().unwrap())
        .join(report["file_name"].as_str().unwrap());
    let retained = saved.with_extension("retained");
    std::fs::rename(&saved, &retained).unwrap();
    home.refused_as(Some(OPENING), &close, b"", "group_close_refused");
    std::fs::rename(&retained, &saved).unwrap();
    // A matching report on the invoking caller's PATH cannot attest the external lease.
    let caller_bin = home.root.bin();
    std::fs::create_dir_all(&caller_bin).unwrap();
    let forged = json!({
        "id": "close-fence", "owner": "external-owner", "group": "g-23",
        "revision": 2, "active": true, "valid_until": i64::MAX, "active_writers": [],
    });
    let ran = home.root.path().join("forged-verifier-ran");
    let forged = format!(
        "#!/bin/sh\n: > '{}'\nprintf '%s\\n' '{}'\n",
        ran.display(),
        forged
    );
    support::write_executable(&caller_bin.join("formation-close-fence"), forged.as_bytes());
    // The built binary reads the real system path, which may hold no checker, a working one or
    // a broken one. Each refuses at the fence without running the caller's verifier.
    let refused_at_fence = |output: Output| {
        assert!(!output.status.success(), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "group_close_refused");
        assert!(
            error["error"].as_str().unwrap().contains("fence"),
            "{error}"
        );
        assert!(!ran.exists(), "the caller's verifier ran");
        assert_eq!(home.show("g-23")["status"], "suspended");
    };
    refused_at_fence(home.run_as(Some(OPENING), &close, b""));
    // Relocating the Formation executable beside a caller-owned verifier cannot
    // change the system authority path either.
    let relocated = caller_bin.join("formation");
    std::fs::copy(env!("CARGO_BIN_EXE_formation"), &relocated).unwrap();
    std::fs::write(caller_bin.join("owner"), "external-owner\n").unwrap();
    let mut command = home.command_for(&relocated, Some(OPENING));
    command.args(&close);
    refused_at_fence(support::output_with_input(
        &mut command,
        home.root.path(),
        b"",
    ));
    for (owner, active, valid_until) in [
        ("external-owner", true, 1),
        ("external-owner", false, i64::MAX),
        ("different-owner", true, i64::MAX),
    ] {
        let error = close_with_port(&home, key, None, owner, active, valid_until).unwrap_err();
        assert_eq!(error["code"], "group_close_refused");
    }
    let archived = close_with_port(&home, key, None, "external-owner", true, i64::MAX).unwrap();
    assert_eq!(archived["revision"], 3);
    assert_eq!(archived["closure"]["kind"], "verified");
    assert_eq!(archived["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(home.ok_as(Some(OPENING), &close, b""), archived);
    home.refused_as(Some(LIEUTENANT), &close, b"", "group_close_refused");
    assert_eq!(
        history_kinds(&home.path())
            .iter()
            .filter(|kind| **kind == GroupChangeKind::Close)
            .count(),
        1
    );
    assert!(saved.is_file());
    let snapshot = store.read().unwrap();
    let archive = snapshot
        .group(&id)
        .unwrap()
        .handoff_archive()
        .unwrap()
        .unwrap();
    assert_eq!(archive.revision, 3);
    assert_eq!(archive.drafts.len(), 5);
    let mut archive_view = home.command(None);
    archive_view.args(["group", "handoff", "g-23", "--json"]);
    let output = support::on_terminal(archive_view);
    assert!(output.status.success(), "{}", output.stderr);
    let view: Value = serde_json::from_str(&output.stdout).unwrap();
    assert_eq!(view["revision"], 3);
    assert_eq!(view["closure"]["kind"], "verified");
    let late = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "orbit",
        "--write",
        "--revision",
        "2",
        "--json",
    ];
    home.refused_as(
        Some(LIEUTENANT),
        &late,
        b"late edit",
        "group_handoff_refused",
    );
}

/// Write a close inventory with a fixed mode. The CLI refuses a file writable by group or other
/// users, so the mode must not follow the umask.
fn write_inventory(path: &Path, inventory: &Value) {
    std::fs::write(path, inventory.to_string()).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn close_args<'a>(id: &'a str, incomplete: Option<&'a str>) -> Vec<&'a str> {
    let mut args = vec![
        "group",
        "close",
        "g-23",
        "--revision",
        "2",
        "--inventory",
        id,
        "--confirm",
        "--json",
    ];
    if let Some(reason) = incomplete {
        args.extend(["--incomplete", reason]);
    }
    args
}

fn write_report(
    home: &Home,
    unit: &str,
    session: &str,
    revision: &str,
    evidence: Option<&str>,
) -> Value {
    let mut args = vec![
        "group",
        "handoff",
        "g-23",
        "--unit",
        unit,
        "--write",
        "--revision",
        revision,
        "--json",
    ];
    if let Some(evidence) = evidence {
        args.extend(["--evidence", evidence]);
    }
    home.ok_as(Some(session), &args, b"Scoped platoon results")
}

fn write_summary(home: &Home, revision: &str, reviewed: &[&str]) -> Value {
    let mut args = vec![
        "group",
        "handoff",
        "g-23",
        "--write",
        "--revision",
        revision,
        "--json",
    ];
    for unit in reviewed {
        args.extend(["--review", unit]);
    }
    home.ok_as(Some(OPENING), &args, b"Reviewed group summary")
}

fn save_close_fixture(
    home: &Home,
    name: &str,
    session: &str,
    revision: u64,
    contents: &[u8],
) -> Value {
    let scratch = home.root.path().join(format!("{name}.json"));
    std::fs::write(&scratch, contents).unwrap();
    let seat = match session {
        OPENING => "0-colonel",
        LIEUTENANT => "orbit-lt",
        _ => panic!("unexpected fixture session"),
    };
    let id = evidence::save(
        &home.path(),
        "g-23",
        seat,
        Some(session),
        &scratch,
        Some(revision),
    );
    std::fs::remove_file(scratch).unwrap();
    json!({"artifact_id":id.as_str(),"file_name":format!("{name}.json")})
}

#[test]
fn incomplete_group_close_requires_bound_acceptance_and_keeps_pinned_waivers() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n[duty.lieutenant]\nclosing=\"Finish the report\"\n");
    let plan = edited(|plan| {
        plan["units"]
            .as_array_mut()
            .unwrap()
            .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
    });
    home.open("incomplete-fixture", &plan);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let snap = store.read().unwrap();
    let group = snap.group(&id).unwrap();
    let generation = group
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap()
        .generation
        .to_string();
    let digest = group.pinned_duty().unwrap().unwrap().digest;
    drop(snap);
    home.ok_as(
        Some(OPENING),
        &[
            "duty",
            "waive",
            "orbit-lt",
            "--group",
            "g-23",
            "--phase",
            "closing",
            "--generation",
            &generation,
            "--reason",
            "original closing waiver",
            "--json",
        ],
        b"",
    );
    home.write_duty(b"[duty.global]\n");
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    let mut inventory = json!({
        "admission_fence": {"id":"close-fence", "owner":"external-owner"},
        "reconciled": true,
        "active_writers": [],
        "evidence": [],
        "outstanding": [],
    });
    let acceptance = |session: &str, name: &str, item: &str, stored_revision| {
        let saved = save_close_fixture(
            &home,
            name,
            session,
            stored_revision,
            json!({"group":"g-23","revision":2,"item":item})
                .to_string()
                .as_bytes(),
        );
        format!("g-23/{}", saved["artifact_id"].as_str().unwrap())
    };
    let mut capture =
        |name: &str, accepted: &[(&str, String)]| {
            inventory["outstanding"] =
                json!(accepted.iter().map(|(item, reference)| json!({
            "item": item, "successor": "orbit-lt", "next_action": "Verify candidate",
            "acceptance": reference,
        })).collect::<Vec<_>>());
            let saved = save_close_fixture(
                &home,
                name,
                OPENING,
                2,
                serde_json::to_string(&inventory).unwrap().as_bytes(),
            );
            saved["artifact_id"].as_str().unwrap().to_owned()
        };
    let duty = "duty/orbit-lt/closing";
    let wrong = capture(
        "wrong-inventory",
        &[(duty, acceptance(OPENING, "wrong-author", duty, 2))],
    );
    let stale = capture(
        "stale-inventory",
        &[(duty, acceptance(LIEUTENANT, "stale-revision", duty, 1))],
    );
    let unrelated = capture(
        "unrelated-inventory",
        &[(
            "orbit-work",
            acceptance(LIEUTENANT, "unrelated-acceptance", "orbit-work", 2),
        )],
    );
    let key = capture(
        "handoff-inventory",
        &[
            (duty, acceptance(LIEUTENANT, "right-author", duty, 2)),
            (
                "handoff/orbit",
                acceptance(LIEUTENANT, "accept-orbit", "handoff/orbit", 2),
            ),
            (
                "handoff-summary",
                acceptance(LIEUTENANT, "accept-summary", "handoff-summary", 2),
            ),
        ],
    );
    let args = |id| {
        [
            "group",
            "close",
            "g-23",
            "--revision",
            "2",
            "--inventory",
            id,
            "--confirm",
            "--json",
        ]
    };
    let mut incomplete = args(&wrong).to_vec();
    incomplete.extend(["--incomplete", "Duty audit pending"]);
    home.refused_as(Some(OPENING), &incomplete, b"", "group_close_refused");
    let mut stale_close = args(&stale).to_vec();
    stale_close.extend(["--incomplete", "Duty audit pending"]);
    let refusal = home.run_as(Some(OPENING), &stale_close, b"");
    assert!(!refusal.status.success());
    let error: Value = serde_json::from_slice(&refusal.stderr).unwrap();
    assert_eq!(error["code"], "group_close_refused");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("successor acceptance must be stored at the inventory revision")
    );
    let mut missing = args(&unrelated).to_vec();
    missing.extend(["--incomplete", "Wrong item"]);
    let refusal = home.run_as(Some(OPENING), &missing, b"");
    assert!(!refusal.status.success());
    let error: Value = serde_json::from_slice(&refusal.stderr).unwrap();
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("missing successor acceptance")
    );
    home.refused_as(Some(OPENING), &args(&key), b"", "group_close_refused");
    let mut incomplete = args(&key).to_vec();
    incomplete.extend(["--incomplete", "Duty audit pending"]);
    let archived = close_with_port(
        &home,
        &key,
        Some("Duty audit pending"),
        "external-owner",
        true,
        i64::MAX,
    )
    .unwrap();
    assert_eq!(archived["closure"]["kind"], "incomplete");
    assert_eq!(archived["closure"]["successors"], json!(["orbit-lt"]));
    assert!(
        archived["closure"]["reason"]
            .as_str()
            .unwrap()
            .contains("closing duty")
    );
    assert!(
        archived["closure"]["reason"]
            .as_str()
            .unwrap()
            .contains("handoff/orbit")
    );
    let mut archive_view = home.command(None);
    archive_view.args(["group", "handoff", "g-23", "--json"]);
    let output = support::on_terminal(archive_view);
    assert!(output.status.success(), "{}", output.stderr);
    let view: Value = serde_json::from_str(&output.stdout).unwrap();
    assert_eq!(view["revision"], 3);
    assert_eq!(view["available"], false);
    assert_eq!(view["closure"]["kind"], "incomplete");
    assert_eq!(view["closure"]["successors"], json!(["orbit-lt"]));
    assert!(
        view["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["id"] == "handoff/orbit" && entry["successor"] == "orbit-lt" })
    );
    let mut markdown = home.command(None);
    markdown.args(["group", "handoff", "g-23", "--markdown"]);
    let output = support::on_terminal(markdown);
    assert!(output.status.success(), "{}", output.stderr);
    assert!(output.stdout.contains("Closure incomplete"));
    assert!(output.stdout.contains("Accepting successors orbit-lt"));
    assert!(output.stdout.contains("`handoff/orbit`"));
    let snap = store.read().unwrap();
    let group = snap.group(&id).unwrap();
    let history = group.duty_history("orbit-lt").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].digest, digest);
    assert_eq!(
        history[0].action,
        formation_store::contract::duty::Action::Waive
    );
    assert_eq!(group.pinned_duty().unwrap().unwrap().digest, digest);
}

#[test]
fn verified_group_close_reports_pending_mode_handoffs_as_gaps() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    home.open("pending-mode-fixture", PLAN);
    home.join("0-colonel", OPENING);
    let pending = home.ok_as(
        Some(OPENING),
        &[
            "unit", "update", "orbit", "--mode", "defend", "--group", "g-23", "--json",
        ],
        b"",
    );
    assert!(pending["accepted_by"].is_null());
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "2",
            "--json",
        ],
        b"",
    );
    let inventory = json!({
        "admission_fence": {"id":"close-fence", "owner":"external-owner"},
        "reconciled": true, "active_writers": [], "evidence": [], "outstanding": []
    });
    let receipt = save_close_fixture(
        &home,
        "pending-mode-inventory",
        OPENING,
        3,
        inventory.to_string().as_bytes(),
    );
    let key = receipt["artifact_id"].as_str().unwrap();
    let refusal = home.run_as(
        Some(OPENING),
        &[
            "group",
            "close",
            "g-23",
            "--revision",
            "3",
            "--inventory",
            key,
            "--confirm",
            "--json",
        ],
        b"",
    );
    assert!(!refusal.status.success());
    let error: Value = serde_json::from_slice(&refusal.stderr).unwrap();
    assert!(error["error"].as_str().unwrap().contains("mode/orbit"));
    assert_eq!(home.show("g-23")["status"], "suspended");
}

/// The whole path on a host without a fence checker: open, suspend, close on the closer's word,
/// and open a successor that reads the handoff. The checker's state comes from the close port
/// fixture, never from this host.
#[test]
fn a_group_closes_on_the_closers_confirmation_and_hands_off_to_its_successor() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    let plan = edited(|plan| {
        plan["units"]
            .as_array_mut()
            .unwrap()
            .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
    });
    home.open("confirmed-close", &plan);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    write_report(&home, "orbit", LIEUTENANT, "0", None);
    write_summary(&home, "0", &["orbit=1"]);
    let suspend = [
        "group",
        "update",
        "g-23",
        "--suspend",
        "--revision",
        "1",
        "--json",
    ];
    home.ok(&suspend, b"");

    let path = home.root.path().join("inventory.json");
    let save_args = [
        "group",
        "close",
        "g-23",
        "--revision",
        "2",
        "--inventory-file",
        path.to_str().unwrap(),
        "--json",
    ];
    let inventory = |confirmation: Value| {
        json!({
            "reconciled": true, "active_writers": [], "evidence": [], "outstanding": [],
            "closer_confirmation": confirmation,
        })
    };
    let confirmed = json!({"revision": 2, "no_outside_writers": true});
    for wrong in [
        json!({"revision": 1, "no_outside_writers": true}),
        json!({"revision": 2, "no_outside_writers": false}),
    ] {
        write_inventory(&path, &inventory(wrong));
        home.refused_as(Some(OPENING), &save_args, b"", "group_close_refused");
    }
    for (field, value, reason) in [
        ("reconciled", None, "missing field `reconciled`"),
        (
            "evidence",
            Some(json!("none")),
            "invalid type: string \"none\"",
        ),
        ("notes", Some(json!([])), "unknown field `notes`"),
    ] {
        let mut document = inventory(confirmed.clone());
        let fields = document.as_object_mut().unwrap();
        match value {
            Some(value) => fields.insert(field.to_owned(), value),
            None => fields.remove(field),
        };
        write_inventory(&path, &document);
        let out = home.run_as(Some(OPENING), &save_args, b"");
        assert_eq!(out.status.code(), Some(1), "{field}: {out:?}");
        let error = String::from_utf8(out.stderr).unwrap().replace("\\\"", "\"");
        assert!(error.contains(reason), "{field}: {error}");
    }
    let save = |document: &Value| {
        write_inventory(&path, document);
        let saved = home.ok_as(Some(OPENING), &save_args, b"");
        saved["artifact_id"].as_str().unwrap().to_owned()
    };
    let refused = |key: &str, message: &str| {
        let error = close_without_checker(&home, key, None).unwrap_err();
        assert_eq!(error["code"], "group_close_refused");
        assert!(
            error["message"].as_str().unwrap().contains(message),
            "{error}"
        );
        assert_eq!(home.show("g-23")["status"], "suspended");
    };
    refused(
        &save(&inventory(Value::Null)),
        r#""closer_confirmation": {"revision": 2, "no_outside_writers": true}"#,
    );
    let mut busy = inventory(confirmed.clone());
    busy["active_writers"] = json!(["task-1"]);
    let writer = save_close_fixture(&home, "busy", OPENING, 2, busy.to_string().as_bytes());
    refused(
        writer["artifact_id"].as_str().unwrap(),
        "writers remain active",
    );
    let document = inventory(confirmed);
    let other = save_close_fixture(
        &home,
        "other",
        LIEUTENANT,
        2,
        document.to_string().as_bytes(),
    );
    refused(
        other["artifact_id"].as_str().unwrap(),
        "saved by the closing seat",
    );

    let key = save(&document);
    // An installed checker decides, whatever the closer confirmed.
    for (installed, message) in [
        ("trusted", "admission_fence"),
        ("untrusted", "untrusted checker"),
    ] {
        let port = json!({
            "inventory": key, "incomplete": null, "owner": "external-owner",
            "observation": {}, "installed": installed,
        });
        let error = run_close_port(&home, port).unwrap_err();
        assert!(
            error["message"].as_str().unwrap().contains(message),
            "{error}"
        );
    }
    let mut both = document.clone();
    both["admission_fence"] = json!({"id": "close-fence", "owner": "external-owner"});
    let both = save(&both);
    let failing = json!({
        "inventory": both, "incomplete": null, "owner": "external-owner",
        "observation": {}, "installed": "failing",
    });
    let error = run_close_port(&home, failing).unwrap_err();
    assert_eq!(error["message"], "checker failed", "{error}");
    close_with_port(&home, &both, None, "external-owner", false, i64::MAX).unwrap_err();
    assert_eq!(home.show("g-23")["status"], "suspended");

    let archived = close_without_checker(&home, &key, None).unwrap();
    assert_eq!(archived["revision"], 3);
    let shown = home.show("g-23");
    let reason = shown["close_reason"].as_str().unwrap();
    assert_eq!(archived["closure"]["reason"], reason);
    let stated = reason
        .strip_prefix("verified close. Stated by 0-colonel at ")
        .unwrap_or_else(|| panic!("{reason}"));
    let (at, rest) = stated.split_once(' ').unwrap();
    assert!(at.ends_with('Z') && at.contains('T'), "{reason}");
    assert_eq!(
        rest,
        "for revision 2: no outside writer still works for this group. \
         This is the closer's statement, not a verified observation"
    );
    assert_eq!(
        home.ok_as(Some(OPENING), &close_args(&key, None), b""),
        archived
    );

    let mut open = home.command(None);
    open.args(["group", "add", "--attempt", "next"]).args([
        "--scribe-id",
        "g-24",
        "--from",
        "g-23",
        "--json",
    ]);
    let opened = support::on_terminal_with_input(open, home.root.path(), &plan);
    assert!(opened.status.success(), "{}", opened.stderr);
    let opened: Value = serde_json::from_str(&opened.stdout).unwrap();
    assert_eq!(
        opened["predecessor"],
        json!({"group": "g-23", "revision": 3, "handoff_available": true})
    );
    home.ok_as(
        Some("successor-session"),
        &["mail", "join", "orbit-lt", "--group", "g-24", "--json"],
        b"",
    );
    let read = ["group", "handoff", "g-23", "--unit", "orbit", "--json"];
    let handoff = home.ok_as(Some("successor-session"), &read, b"");
    assert_eq!(handoff["drafts"][0]["body"], "Scoped platoon results");
}

// A system-wide installation requires root. Run the public core command through its
// host port in a fixture subprocess so the test never alters process env or /etc.
fn close_with_port(
    home: &Home,
    inventory: &str,
    incomplete: Option<&str>,
    owner: &str,
    active: bool,
    valid_until: i64,
) -> Result<Value, Value> {
    let observation = json!({
        "id": "close-fence", "owner": "external-owner", "group": "g-23",
        "revision": 2, "active": active, "valid_until": valid_until, "active_writers": []
    });
    run_close_port(
        home,
        json!({
            "inventory": inventory, "incomplete": incomplete, "owner": owner,
            "observation": observation, "installed": "trusted",
        }),
    )
}

/// Close as [`close_with_port`] does, under a live fence for a later suspended revision.
fn close_at_revision(home: &Home, inventory: &str, revision: u64) -> Result<Value, Value> {
    let observation = json!({
        "id": "close-fence", "owner": "external-owner", "group": "g-23",
        "revision": revision, "active": true, "valid_until": i64::MAX, "active_writers": []
    });
    run_close_port(
        home,
        json!({
            "inventory": inventory, "incomplete": null, "owner": "external-owner",
            "observation": observation, "installed": "trusted",
        }),
    )
}

/// Close as [`close_with_port`] does, on a host with no checker installed.
fn close_without_checker(
    home: &Home,
    inventory: &str,
    incomplete: Option<&str>,
) -> Result<Value, Value> {
    run_close_port(
        home,
        json!({
            "inventory": inventory, "incomplete": incomplete, "owner": "external-owner",
            "observation": {}, "installed": "absent",
        }),
    )
}

fn run_close_port(home: &Home, mut input: Value) -> Result<Value, Value> {
    let result_path = home.root.path().join("close-port-result.json");
    input["result_path"] = json!(result_path);
    let test_binary = std::env::current_exe().unwrap();
    let mut command = home.command_for(&test_binary, Some(OPENING));
    command
        .env("FORMATION_CLOSE_PORT_FIXTURE", input.to_string())
        .args([
            "--exact",
            "close_port_fixture_entry",
            "--nocapture",
            "--ignored",
        ]);
    let out = support::output_with_input(&mut command, home.root.path(), b"");
    assert!(out.status.success(), "{out:?}");
    let result: Value = serde_json::from_slice(&std::fs::read(result_path).unwrap()).unwrap();
    if let Some(error) = result.get("error") {
        Err(error.clone())
    } else {
        Ok(result["ok"].clone())
    }
}

#[test]
#[ignore = "fixture subprocess used by the group close tests"]
fn close_port_fixture_entry() {
    use formation_core::app::roster::{self, CloseRequest, Command, FencePort, Outcome};

    struct ObservedPort(String, Vec<u8>, String);

    impl FencePort for ObservedPort {
        fn installed(&self) -> Result<bool, formation_core::Error> {
            match self.2.as_str() {
                "absent" => Ok(false),
                "untrusted" => Err(formation_core::Error::new(
                    formation_core::Kind::Refused,
                    "group_close_refused",
                    std::io::Error::other("untrusted checker"),
                )),
                _ => Ok(true),
            }
        }

        fn observe(
            &self,
            args: &[String],
            _: std::time::Duration,
        ) -> Result<(String, Vec<u8>), formation_core::Error> {
            if self.2 == "failing" {
                return Err(formation_core::Error::new(
                    formation_core::Kind::Refused,
                    "group_close_refused",
                    std::io::Error::other("checker failed"),
                ));
            }
            let observed: Value = serde_json::from_slice(&self.1).unwrap();
            assert_eq!(
                args,
                [
                    "status",
                    "--group",
                    "g-23",
                    "--revision",
                    &observed["revision"].to_string(),
                    "--fence",
                    "close-fence"
                ],
            );
            Ok((self.0.clone(), self.1.clone()))
        }
    }

    let input = std::env::var("FORMATION_CLOSE_PORT_FIXTURE").unwrap();
    let fixture: Value = serde_json::from_str(&input).unwrap();
    let command = Command::CloseGroup(CloseRequest {
        group: "g-23".into(),
        revision: fixture["observation"]["revision"].as_u64().unwrap_or(2),
        inventory: fixture["inventory"].as_str().unwrap().into(),
        incomplete: fixture["incomplete"].as_str().map(str::to_owned),
        host: Box::new(ObservedPort(
            fixture["owner"].as_str().unwrap().into(),
            serde_json::to_vec(&fixture["observation"]).unwrap(),
            fixture["installed"].as_str().unwrap().into(),
        )),
    });
    let env = formation_core::Env::from_process();
    let value = roster::exec(&env, command, |result| match result {
        Ok(Outcome::GroupClosed(archive)) => json!({"ok": archive}),
        Ok(_) => panic!("unexpected roster outcome"),
        Err(error) => json!({"error": {"code": error.code(), "message": error.to_string()}}),
    });
    std::fs::write(fixture["result_path"].as_str().unwrap(), value.to_string()).unwrap();
}

/// Whether this host lets the built program reach the plain close at all.
///
/// The program first checks the real `/etc`, and refuses every close when `/` or `/etc` is not
/// protected and owned by root. Some sandboxes map those to other owners. A test that needs the
/// check then says so and stops, because the program has no way to move or skip it. Hosted CI
/// always runs these tests, so an unsuitable runner fails there.
#[expect(
    clippy::explicit_write,
    reason = "the harness hides what a passing test prints through eprintln"
)]
fn runs_the_host_fence_check(test: &str) -> bool {
    use std::io::Write as _;
    use std::os::unix::fs::MetadataExt as _;

    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        return true;
    }
    let system = Path::new("/etc").canonicalize().unwrap();
    let unprotected = system.ancestors().find(|path| {
        let meta = std::fs::symlink_metadata(path).unwrap();
        meta.uid() != 0 || meta.mode() & 0o022 != 0
    });
    let Some(path) = unprotected else {
        return true;
    };
    writeln!(
        std::io::stderr(),
        "SKIPPED {test}: {} is not a protected directory owned by root on this host",
        path.display()
    )
    .unwrap();
    false
}

fn plain_close(home: &Home, extra: &[&str]) -> support::OnTerminal {
    let mut command = home.command(None);
    command.args(["group", "close", "g-23"]).args(extra);
    support::on_terminal(command)
}

/// The stored state and revision, which other rows cannot stop from being read.
fn lifecycle(home: &Home) -> (GroupLifecycle, u64) {
    let store = HomeStore::open(&home.path()).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    (group.record().lifecycle.clone(), group.record().revision)
}

/// The plain close refuses, names `found`, and leaves the group as it was.
fn assert_full_close(home: &Home, found: &str) {
    let before = lifecycle(home);
    let refused = plain_close(home, &["--confirm", "--json"]);
    assert_eq!(
        refused.status.code(),
        Some(1),
        "{found}: {}",
        refused.stdout
    );
    let error: Value = serde_json::from_str(&refused.stderr).unwrap();
    assert_eq!(error["code"], "full_close_required", "{error}");
    let message = error["error"].as_str().unwrap();
    assert!(message.contains(found), "{found}: {message}");
    assert!(message.contains("--inventory is the ID of"), "{message}");
    assert_eq!(lifecycle(home), before, "{found}");
}

#[test]
fn an_unused_group_closes_on_the_generals_plain_confirmation() {
    if !runs_the_host_fence_check("an_unused_group_closes_on_the_generals_plain_confirmation") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let opened = home.show("g-23");

    let preview = plain_close(&home, &[]);
    assert!(preview.status.success(), "{}", preview.stderr);
    assert!(
        preview
            .stdout
            .starts_with("group g-23 was never used: opened ")
    );
    assert!(preview.stdout.contains("0-colonel"), "{}", preview.stdout);
    assert_eq!(
        preview.stderr,
        "Nothing changed. Close it for good: formation group close g-23 --confirm\n"
    );
    let json: Value = serde_json::from_str(&plain_close(&home, &["--json"]).stdout).unwrap();
    assert_eq!(
        (&json["group"], &json["closed"]),
        (&json!("g-23"), &json!(false))
    );
    assert_eq!(home.show("g-23"), opened);

    // Only the general can, and only from a terminal.
    for session in [None, Some(OPENING)] {
        for args in [&["--json"][..], &["--confirm", "--json"]] {
            let args = [&["group", "close", "g-23"], args].concat();
            home.refused_as(session, &args, b"", "full_close_required");
        }
    }
    let mut session = home.command(Some(OPENING));
    session.args(["group", "close", "g-23", "--confirm"]);
    let refused = support::on_terminal(session);
    assert!(
        refused.stderr.contains("only the general"),
        "{}",
        refused.stderr
    );
    assert_eq!(home.show("g-23"), opened);

    let closed = plain_close(&home, &["--confirm"]);
    assert!(closed.status.success(), "{}", closed.stderr);
    let archive = home.show("g-23");
    assert_eq!(archive["status"], "closed");
    assert_eq!(archive["closed_by"], "general");
    assert_eq!(
        archive["close_reason"],
        "unused: no seat was held and no work was recorded"
    );
    let mut show = home.command(None);
    show.args(["group", "show", "g-23"]);
    let shown = support::on_terminal(show).stdout;
    assert!(
        shown.contains("by general (verified): unused: no seat was held"),
        "{shown}"
    );
    home.assert_only_the_database();

    let again = plain_close(&home, &["--confirm"]);
    assert_eq!(again.stderr, "error: group is already closed\n");
}

#[test]
fn a_seat_joined_or_a_message_sent_after_the_preview_stops_the_plain_close() {
    if !runs_the_host_fence_check(
        "a_seat_joined_or_a_message_sent_after_the_preview_stops_the_plain_close",
    ) {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    assert!(plain_close(&home, &[]).status.success());
    home.join("0-colonel", OPENING);
    assert_full_close(&home, "joined seat: 1");

    let mut send = home.command(None);
    send.args([
        "mail",
        "send",
        "0-colonel",
        "--group",
        "g-23",
        "--id",
        "one",
        "--body",
        "hi",
    ]);
    assert!(support::on_terminal(send).status.success());
    assert_full_close(&home, "message: 1");
}

#[test]
fn every_table_of_a_group_is_classified_and_any_work_needs_the_full_close() {
    if !runs_the_host_fence_check(
        "every_table_of_a_group_is_classified_and_any_work_needs_the_full_close",
    ) {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let database = home.path().join("formation.sqlite3");
    let python = |script: &str| -> Value {
        let mut command = home.root.command("python3");
        command.args(["-c", script, database.to_str().unwrap()]);
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let tables = python(
        "import json, sqlite3, sys\n\
         conn = sqlite3.connect(sys.argv[1])\n\
         out = {}\n\
         names = conn.execute(\"SELECT name FROM sqlite_master WHERE type = 'table' \"\n\
         \x20   \"AND name NOT GLOB 'sqlite_*'\").fetchall()\n\
         for (name,) in names:\n\
         \x20   out[name] = [[r[1], r[2]] for r in conn.execute(f'PRAGMA table_info({name})')]\n\
         print(json.dumps(out))",
    );
    let mut known = [CONDITIONAL_TABLES, USED_TABLES].concat();
    known.extend(HARMLESS_TABLES.iter().map(|(table, _)| *table));
    known.sort_unstable();
    let found: Vec<&str> = tables
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        found, known,
        "decide whether a new table's rows mean that a group was used"
    );

    let mut undo = String::new();
    for table in USED_TABLES {
        let columns: Vec<(&str, &str)> = tables[table]
            .as_array()
            .unwrap()
            .iter()
            .map(|column| (column[0].as_str().unwrap(), column[1].as_str().unwrap()))
            .collect();
        // A row names the group in one column, or on either side of a link.
        let owners = columns
            .iter()
            .filter(|(name, _)| name.ends_with("group_id"));
        for (owner, _) in owners.clone() {
            let names: Vec<&str> = columns.iter().map(|(name, _)| *name).collect();
            let values: Vec<&str> = columns
                .iter()
                .map(|(name, kind)| match *kind {
                    _ if name == owner => "'g-23'",
                    "INTEGER" => "7",
                    "BLOB" => "x'07'",
                    _ => "'other'",
                })
                .collect();
            home.sql(&format!(
                "PRAGMA ignore_check_constraints = ON;
                 {undo}
                 INSERT INTO {table} ({}) VALUES ({});",
                names.join(", "),
                values.join(", ")
            ));
            let what = table.trim_start_matches("group_").replace('_', " ");
            assert_full_close(&home, &format!("{what}: 1"));
            undo = format!("DELETE FROM {table} WHERE {owner} = 'g-23';");
        }
    }

    // A table from a newer build, and records that cannot be read, may hold anything.
    home.sql(&format!("{undo} CREATE TABLE later (note TEXT);"));
    assert_full_close(&home, "later: 1");
    home.sql("DROP TABLE later; ALTER TABLE group_hook_waiter RENAME COLUMN expires_at TO gone;");
    assert_full_close(&home, "live hook waiter: cannot be read");
    home.sql("ALTER TABLE group_hook_waiter RENAME COLUMN gone TO expires_at;");

    let folder = home.path().join("groups/g-23/artifacts");
    std::fs::create_dir_all(&folder).unwrap();
    for dir in ["groups", "groups/g-23", "groups/g-23/artifacts"] {
        let private = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(home.path().join(dir), private).unwrap();
    }
    std::fs::write(folder.join("notes.md"), b"kept").unwrap();
    assert_full_close(&home, "saved file: 1");
    std::fs::remove_file(folder.join("notes.md")).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert_full_close(&home, "group folder: cannot be read");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Nothing is left of any case, so the group is unused again.
    let closed = plain_close(&home, &["--confirm"]);
    assert!(closed.status.success(), "{}", closed.stderr);
}

#[test]
fn each_sign_of_work_in_a_planned_row_needs_the_full_close() {
    if !runs_the_host_fence_check("each_sign_of_work_in_a_planned_row_needs_the_full_close") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let seat = "g-23' AND seat = 'orbit-lt";
    let clean = "state = 'planned', token = NULL, expected_generation = NULL, session_id = NULL, \
                 host_provider = NULL, host_model = NULL, host_effort = NULL, generation = NULL, \
                 headless = 0, reason = NULL, title = NULL, title_state = NULL, replacing = 0, \
                 expected_assignment_rev = NULL";
    for (field, value) in [
        ("state", "'starting'"),
        ("state", "'online'"),
        ("state", "'failed'"),
        ("token", "'t'"),
        ("expected_generation", "1"),
        ("session_id", "'s'"),
        ("host_provider", "'claude'"),
        ("host_model", "'m'"),
        ("host_effort", "'e'"),
        ("generation", "1"),
        ("headless", "1"),
        ("reason", "'r'"),
        ("title", "'t'"),
        ("title_state", "'pending'"),
        ("replacing", "1"),
        ("expected_assignment_rev", "1"),
    ] {
        home.sql(&format!(
            "PRAGMA ignore_check_constraints = ON;
             UPDATE group_seat_start SET {clean} WHERE group_id = '{seat}';
             UPDATE group_seat_start SET {field} = {value} WHERE group_id = '{seat}';"
        ));
        assert_full_close(&home, "seat start: 1");
    }

    home.sql(&format!(
        "UPDATE group_seat_start SET {clean} WHERE group_id = '{seat}';
         UPDATE group_roster_seat SET record = 'task-1' WHERE name = 'orbit-lt';"
    ));
    assert_full_close(&home, "was used (orbit-lt names task task-1), so");
    home.sql("UPDATE group_roster_seat SET record = 'task-2' WHERE name = 'canon-lt';");
    assert_full_close(&home, "canon-lt names task task-2, and 1 more");
    home.sql("UPDATE group_roster_seat SET record = unit;");

    // A seat joined without a session is held too. Once released, only its history is left.
    let id = GroupId::try_new("g-23").unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    store
        .write_group(&id, |tx| {
            tx.seats().bind_at("orbit-lt", None, 1).map(|_| ())
        })
        .unwrap();
    assert_full_close(&home, "joined seat: 1");
    home.sql("UPDATE group_seat SET retired_at = 2, generation = 2;");
    let waiter = |until: i64| {
        home.sql(&format!(
            "INSERT OR REPLACE INTO group_hook_waiter
                 (group_id, seat, token, generation, session_id, pid, heartbeat, expires_at)
             VALUES ('g-23', 'orbit-lt', 1, 1, 's', 1, 1, {until});"
        ));
    };
    waiter(i64::from(u32::MAX));
    assert_full_close(&home, "live hook waiter: 1");
    waiter(1);
    let closed = plain_close(&home, &["--confirm"]);
    assert!(closed.status.success(), "{}", closed.stderr);
}

#[test]
fn one_failed_start_attempt_needs_the_full_close() {
    if !runs_the_host_fence_check("one_failed_start_attempt_needs_the_full_close") {
        return;
    }
    let home = Home::new();
    home.install_fake_hosts();
    home.open("opening-1", PLAN);
    home.steer("orbit-lt.fail", "");
    let mut start = home.command(None);
    start.args(["group", "start", "g-23", "--seat", "orbit-lt"]);
    support::on_terminal(start);
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);
    assert_full_close(&home, "seat start: 1");
}

#[test]
fn an_advisors_subject_is_a_task_on_any_other_seat() {
    if !runs_the_host_fence_check("an_advisors_subject_is_a_task_on_any_other_seat") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    // The planned subject is no task on that advisor's own seat, and one on any other.
    home.sql("UPDATE group_roster_seat SET record = 'architecture' WHERE name = 'orbit-lt';");
    assert_full_close(&home, "orbit-lt names task architecture");
    home.sql("UPDATE group_roster_seat SET record = COALESCE(unit, 'architecture');");
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

#[test]
fn a_unit_with_anything_a_plan_does_not_write_needs_the_full_close() {
    if !runs_the_host_fence_check("a_unit_with_anything_a_plan_does_not_write_needs_the_full_close")
    {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let clean = "temporary = 0, scopes = '[]', worktree = NULL, reason = NULL, \
                 exit_condition = NULL, via_seat = NULL, request_id = NULL, retired_at = NULL, \
                 retired_by = NULL, retire_reason = NULL, pickup_claims = NULL, \
                 pickup_evidence = '[]', pickup_worktree = NULL, pickup_helper_results = NULL, \
                 pickup_owner = NULL";
    for (field, value) in [
        ("temporary", "1"),
        ("scopes", "'[\"docs\"]'"),
        ("worktree", "'w'"),
        ("reason", "'r'"),
        ("exit_condition", "'e'"),
        ("via_seat", "'v'"),
        ("request_id", "'q'"),
        ("retired_at", "1"),
        ("retired_by", "'b'"),
        ("retire_reason", "'r'"),
        ("pickup_claims", "'c'"),
        ("pickup_evidence", "'[\"e\"]'"),
        ("pickup_worktree", "'w'"),
        ("pickup_helper_results", "'h'"),
        ("pickup_owner", "'o'"),
    ] {
        home.sql(&format!(
            "UPDATE group_unit SET {clean};
             UPDATE group_unit SET {field} = {value} WHERE unit_id = 'orbit';"
        ));
        assert_full_close(&home, "unit with work: 1");
    }
    home.sql(&format!("UPDATE group_unit SET {clean};"));
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

#[test]
fn a_number_given_out_needs_the_full_close_after_its_row_is_gone() {
    if !runs_the_host_fence_check("a_number_given_out_needs_the_full_close_after_its_row_is_gone") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    // A number that was given out shows a record whose row is gone.
    for field in [
        "last_receipt",
        "last_grant_id",
        "last_rule_seq",
        "last_watch_participant_id",
    ] {
        home.sql(&format!(
            "DELETE FROM group_sequence;
             INSERT INTO group_sequence (group_id, {field}) VALUES ('g-23', 1);"
        ));
        assert_full_close(&home, "numbered record: 1");
    }
    home.sql("DELETE FROM group_sequence;");
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

#[test]
fn a_seat_counts_as_held_until_its_history_says_it_was_left() {
    if !runs_the_host_fence_check("a_seat_counts_as_held_until_its_history_says_it_was_left") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let id = GroupId::try_new("g-23").unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    store
        .write_group(&id, |tx| {
            tx.seats().bind_at("orbit-lt", None, 1).map(|_| ())
        })
        .unwrap();
    // The seat counts as held even where its history is missing.
    home.sql("DELETE FROM group_seat_history;");
    assert_full_close(&home, "joined seat: 1");
    home.sql("UPDATE group_seat SET hook_busy = 1, session_id = NULL;");
    assert_full_close(&home, "joined seat: 1");
    home.sql(
        "UPDATE group_seat SET hook_busy = NULL;
         INSERT INTO group_seat_history (group_id, seat, generation, event, at)
         VALUES ('g-23', 'orbit-lt', 1, 'unbind', 2);",
    );
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

/// A host that cannot start a seat releases the start. Its trace outlives the seat.
#[test]
fn a_released_start_needs_the_full_close_after_its_seat_left_the_plan() {
    if !runs_the_host_fence_check(
        "a_released_start_needs_the_full_close_after_its_seat_left_the_plan",
    ) {
        return;
    }
    let home = Home::new();
    home.install_fake_hosts();
    let host = home.root.bin().join("formation-host-codex");
    std::fs::write(
        &host,
        "#!/bin/sh\ncat >/dev/null\necho '{\"unsupported\":true}'\n",
    )
    .unwrap();
    home.open("opening-1", PLAN);
    let mut start = home.command(None);
    start.args(["group", "start", "g-23", "--seat", "orbit-lt", "--json"]);
    let report = support::on_terminal(start).stdout;
    assert!(report.contains("\"manual\""), "{report}");
    assert_full_close(&home, "seat start: 1");

    let smaller = edited(|plan| {
        let units = plan["units"].as_array_mut().unwrap();
        units.retain(|unit| unit["id"] != "orbit");
    });
    let revision = home.show("g-23")["revision"].to_string();
    let args = [
        "group",
        "apply",
        "g-23",
        "--revision",
        &revision,
        "--confirm",
        "--json",
    ];
    let applied = home.ok(&args, &smaller);
    assert_eq!(applied["applied"], true);
    assert_full_close(&home, "seat start: 1");
}

#[test]
fn a_full_close_without_its_arguments_names_them_and_the_next_command() {
    if !runs_the_host_fence_check(
        "a_full_close_without_its_arguments_names_them_and_the_next_command",
    ) {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let partial = plain_close(&home, &["--revision", "1"]);
    assert_eq!(
        partial.stderr,
        "error: group g-23 was never used. Close it with: formation group close g-23 --confirm\n"
    );
    // Every full-close flag on a group that needs no inventory gets the plain close's own code,
    // and the JSON caller is told the same command as the human one.
    let before = lifecycle(&home);
    for flags in [
        &["--revision", "1"][..],
        &["--inventory", "ARTIFACT"],
        &["--inventory-file", "inventory.json"],
        &["--incomplete", "stopped early"],
    ] {
        let args = [flags, &["--json"]].concat();
        let refused = plain_close(&home, &args);
        assert_eq!(
            refused.status.code(),
            Some(1),
            "{flags:?}: {}",
            refused.stdout
        );
        let error: Value = serde_json::from_str(&refused.stderr).unwrap();
        assert_eq!(error["code"], "plain_close_required", "{flags:?}: {error}");
        assert_eq!(
            error["error"],
            "group g-23 was never used. Close it with: formation group close g-23 --confirm",
            "{flags:?}"
        );
    }
    assert_eq!(lifecycle(&home), before);
    home.join("0-colonel", OPENING);
    let active = plain_close(&home, &[]).stderr;
    assert!(
        active.contains("formation group update g-23 --revision 1 --suspend\n"),
        "{active}"
    );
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
    let suspended = plain_close(&home, &["--revision", "2"]).stderr;
    assert!(
        suspended.contains("--revision 2 --inventory-file inventory.json"),
        "{suspended}"
    );
    // A group that was used still needs the full close, so its code stays full_close_required.
    let used = plain_close(&home, &["--revision", "2", "--json"]);
    let error: Value = serde_json::from_str(&used.stderr).unwrap();
    assert_eq!(error["code"], "full_close_required", "{error}");
}

/// The host's checker decides alone where there is one, and a change made between the first read
/// and the archive is seen. The command runs through its host port in a fixture subprocess. A
/// full-close flag (`partial`) on a group nobody used changes only the code of its refusal.
#[test]
fn an_installed_checker_or_a_late_join_stops_the_plain_close() {
    for (host, partial, code) in [
        ("trusted", false, "full_close_required"),
        ("untrusted", false, "group_close_refused"),
        ("late", false, "full_close_required"),
        ("absent", false, ""),
        ("absent", true, "plain_close_required"),
        ("trusted", true, "full_close_required"),
    ] {
        let home = Home::new();
        home.open("opening-1", PLAN);
        let result = home.root.path().join("result.json");
        let mut command = home.command_for(&std::env::current_exe().unwrap(), None);
        command
            .env("FORMATION_PLAIN_CLOSE", host)
            .env("FORMATION_PLAIN_CLOSE_HOME", home.path())
            .env("FORMATION_PLAIN_CLOSE_RESULT", &result)
            .args([
                "--exact",
                "plain_close_fixture_entry",
                "--nocapture",
                "--ignored",
            ]);
        if partial {
            command.env("FORMATION_PLAIN_CLOSE_PARTIAL", "1");
        }
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{out:?}");
        let outcome = std::fs::read_to_string(result).unwrap();
        assert!(
            outcome.starts_with(code) && outcome.is_empty() == code.is_empty(),
            "{host} partial={partial}: {outcome}"
        );
        let status = if code.is_empty() { "closed" } else { "active" };
        assert_eq!(
            home.show("g-23")["status"],
            status,
            "{host} partial={partial}"
        );
    }
}

#[test]
#[ignore = "fixture subprocess used by the plain close test"]
fn plain_close_fixture_entry() {
    use formation_core::app::roster::{self, Command, FencePort, PlainCloseRequest};

    struct Port(String, PathBuf);

    impl FencePort for Port {
        fn installed(&self) -> Result<bool, formation_core::Error> {
            match self.0.as_str() {
                "trusted" => Ok(true),
                "untrusted" => Err(formation_core::Error::new(
                    formation_core::Kind::Refused,
                    "group_close_refused",
                    std::io::Error::other("untrusted checker"),
                )),
                "late" => {
                    // The first read is over: this seat joins before the archive commits.
                    HomeStore::open(&self.1)?
                        .write_group(&GroupId::try_new("g-23").unwrap(), |tx| {
                            tx.seats().bind_at("orbit-lt", None, 1).map(|_| ())
                        })?;
                    Ok(false)
                }
                _ => Ok(false),
            }
        }

        fn observe(
            &self,
            _: &[String],
            _: std::time::Duration,
        ) -> Result<(String, Vec<u8>), formation_core::Error> {
            panic!("a plain close never asks the checker")
        }
    }

    let home = PathBuf::from(std::env::var_os("FORMATION_PLAIN_CLOSE_HOME").unwrap());
    let command = Command::CloseUnusedGroup(PlainCloseRequest {
        group: "g-23".into(),
        confirm: true,
        partial: std::env::var_os("FORMATION_PLAIN_CLOSE_PARTIAL").is_some(),
        host: Box::new(Port(std::env::var("FORMATION_PLAIN_CLOSE").unwrap(), home)),
    });
    let env = formation_core::Env::from_process().with_terminal(true);
    let code = roster::exec(&env, command, |result| match result {
        Ok(_) => String::new(),
        Err(error) => format!("{} {error}", error.code()),
    });
    std::fs::write(
        std::env::var_os("FORMATION_PLAIN_CLOSE_RESULT").unwrap(),
        code,
    )
    .unwrap();
}

#[test]
fn human_status_counts_pickup_gaps_without_retired_seats() {
    let retired_home = Home::new();
    retired_home.open_staffed();
    retired_home.join("orbit-lt", LIEUTENANT);
    retired_home.ok(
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
    let retired_store = HomeStore::open(&retired_home.path()).unwrap();
    let retired_id = GroupId::try_new("g-23").unwrap();
    let now = time::OffsetDateTime::now_utc();
    retired_store
        .write_group(&retired_id, |tx| {
            assert!(tx.seats().touch("orbit-lt", now.unix_timestamp())?);
            Ok(())
        })
        .unwrap();

    let retired_json = retired_home.ok_as(
        Some(LIEUTENANT),
        &["status", "--group", "g-23", "--json"],
        b"",
    );
    let orbit = retired_json["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|platoon| platoon["id"] == "orbit")
        .unwrap();
    let retired = orbit["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == "orbit-sgt-1")
        .unwrap();
    let incumbent = orbit["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == "orbit-lt")
        .unwrap();
    assert_eq!(incumbent["pickup"], "online");
    assert_eq!(retired["pickup"], "retired");
    let mut retired_command = retired_home.command(Some(LIEUTENANT));
    retired_command.args(["status", "--group", "g-23"]);
    let retired_human = support::on_terminal(retired_command);
    assert!(retired_human.status.success(), "{}", retired_human.stderr);
    assert!(
        retired_human
            .stdout
            .lines()
            .any(|line| line.starts_with("orbit ") && line.contains("0 pickup gaps")),
        "{}",
        retired_human.stdout
    );

    let pickup_home = Home::new();
    pickup_home.open_staffed();
    pickup_home.join("orbit-lt", LIEUTENANT);
    let store = HomeStore::open(&pickup_home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let generation = store
        .read()
        .unwrap()
        .group(&id)
        .unwrap()
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap()
        .generation;
    let now = time::OffsetDateTime::now_utc();
    store
        .write_group(&id, |tx| {
            assert!(tx.seats().touch("orbit-lt", now.unix_timestamp())?);
            tx.begin_start(&BeginSeatStart {
                seat: "orbit-lt",
                token: "status-replacement",
                expected_generation: generation,
                replace: true,
                supersedes: None,
                at: now.unix_timestamp(),
            })?;
            Ok(())
        })
        .unwrap();
    let pickup_json = pickup_home.ok_as(
        Some(LIEUTENANT),
        &["status", "--group", "g-23", "--json"],
        b"",
    );
    let orbit = pickup_json["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|platoon| platoon["id"] == "orbit")
        .unwrap();
    let seats = orbit["seats"].as_array().unwrap();
    assert!(
        seats
            .iter()
            .any(|seat| { seat["seat"] == "orbit-sgt-1" && seat["pickup"] == "pending" })
    );
    assert!(seats.iter().any(|seat| {
        seat["seat"] == "orbit-lt" && seat["replacement_pending"].as_bool() == Some(true)
    }));
    let mut pickup_command = pickup_home.command(Some(LIEUTENANT));
    pickup_command.args(["status", "--group", "g-23"]);
    let pickup_human = support::on_terminal(pickup_command);
    assert!(pickup_human.status.success(), "{}", pickup_human.stderr);
    assert!(
        pickup_human
            .stdout
            .lines()
            .any(|line| line.starts_with("orbit ") && line.contains("2 pickup gaps")),
        "{}",
        pickup_human.stdout
    );
}

#[test]
fn status_polls_are_read_only_and_page_real_changes() {
    let home = Home::new();
    home.open("status-fixture", PLAN);
    home.join("0-colonel", OPENING);
    let status = |revision: &str| {
        home.ok_as(
            Some(OPENING),
            &[
                "status",
                "--group",
                "g-23",
                "--after-revision",
                revision,
                "--json",
            ],
            b"",
        )
    };
    let initial = status("0");
    assert_eq!(initial["platoons"].as_array().unwrap().len(), 4);
    assert_eq!(initial["changes"].as_array().unwrap().len(), 1);
    assert_eq!(initial["watches_on"], 0);
    assert!(
        initial["duty_digest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    for _ in 0..24 {
        let view = status("1");
        assert_eq!(view["revision"], 1);
        assert!(view["changes"].as_array().unwrap().is_empty());
    }
    for revision in 1..=24 {
        let revision = revision.to_string();
        let title = format!("Review {revision}");
        home.ok_as(
            Some(OPENING),
            &[
                "group",
                "update",
                "g-23",
                "--revision",
                &revision,
                "--title",
                &title,
                "--json",
            ],
            b"",
        );
    }
    let after = status("1");
    let changes = after["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 24);
    assert_eq!(changes[0]["revision"], 2);
    assert_eq!(changes[23]["revision"], 25);
    assert_eq!(changes[23]["actor"], "0-colonel");
    assert_eq!(after["next_after"], 25);
    assert!(status("25")["changes"].as_array().unwrap().is_empty());
}

#[test]
fn status_reports_pending_replacements_overdue_requests_and_missing_evidence() {
    use formation_store::contract::{GroupUpdate, Request, RequestState};

    let home = Home::new();
    home.write_duty(b"[duty.global]\n[duty.lieutenant]\nstarting=\"Check the opening state\"\n");
    home.open("status-evidence", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let generation = store
        .read()
        .unwrap()
        .group(&id)
        .unwrap()
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap()
        .generation;
    let saved = save_close_fixture(
        &home,
        "status-evidence",
        LIEUTENANT,
        1,
        b"private evidence bytes",
    );
    let artifact = saved["artifact_id"].as_str().unwrap();
    home.ok_as(
        Some(LIEUTENANT),
        &[
            "duty",
            "report",
            "orbit-lt",
            "--group",
            "g-23",
            "--phase",
            "starting",
            "--generation",
            &generation.to_string(),
            "--reason",
            "checked",
            "--artifact",
            artifact,
            "--json",
        ],
        b"",
    );
    let status = |caller: Option<&str>| {
        let args = ["status", "--group", "g-23", "--json"];
        if caller.is_some() {
            return home.ok_as(caller, &args, b"");
        }
        let mut command = home.command(None);
        command.args(args);
        let view = support::on_terminal(command);
        assert!(view.status.success(), "{}", view.stderr);
        serde_json::from_str(&view.stdout).unwrap()
    };
    let gaps = status(None)["gaps"].to_string();
    assert!(gaps.contains("duty/orbit-lt/starting"));
    assert!(!gaps.contains("required duty evidence unavailable"));

    let bytes = home
        .path()
        .join("groups/g-23/artifacts")
        .join(artifact)
        .join(saved["file_name"].as_str().unwrap());
    std::fs::rename(&bytes, bytes.with_extension("retained")).unwrap();
    let now = time::OffsetDateTime::now_utc();
    store
        .write_group(&id, |tx| {
            assert!(tx.seats().touch("orbit-lt", now.unix_timestamp())?);
            tx.begin_start(&BeginSeatStart {
                seat: "orbit-lt",
                token: "status-fixture-replacement",
                expected_generation: generation,
                replace: true,
                supersedes: None,
                at: now.unix_timestamp(),
            })?;
            for (request_id, updated_at) in [
                ("overdue", time::OffsetDateTime::UNIX_EPOCH),
                ("fresh", now),
            ] {
                tx.requests().insert(&Request {
                    id: request_id.to_owned(),
                    asker: "orbit-lt".to_owned(),
                    class: "fixture".to_owned(),
                    workspace: "orbit".to_owned(),
                    binds: vec![],
                    record: "example-record".to_owned(),
                    ask: "Choose the next item".to_owned(),
                    options: vec![],
                    recommendation: "first".to_owned(),
                    blocking: false,
                    opened_at: time::OffsetDateTime::UNIX_EPOCH,
                    updated_at,
                    state: RequestState::Open {
                        holder: Some("orbit-lt".to_owned()),
                    },
                    advice: vec![],
                    overturned: vec![],
                })?;
            }
            Ok(())
        })
        .unwrap();
    let qualified = format!("g-23/{artifact}");
    let other_group = format!("unrelated/{artifact}");
    store
        .write(|tx| {
            tx.groups().update(
                &id,
                &GroupUpdate {
                    expected_revision: 1,
                    kind: GroupChangeKind::Update,
                    title: None,
                    actor: Some("orbit-lt"),
                    reason: "preserve original intervention",
                    at: now.unix_timestamp(),
                    affected_ids: &[],
                    evidence_refs: &[
                        artifact.to_owned(),
                        qualified.clone(),
                        other_group.clone(),
                        "private-external-reference".to_owned(),
                    ],
                },
            )
        })
        .unwrap();

    let view = status(None);
    assert_eq!(view["missed_follow_ups"].as_array().unwrap().len(), 1);
    assert_eq!(view["missed_follow_ups"][0]["request"], "overdue");
    let seat = view["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|platoon| platoon["seats"].as_array().unwrap())
        .find(|seat| seat["seat"] == "orbit-lt")
        .unwrap();
    assert_eq!(seat["pickup"], "online");
    assert_eq!(seat["replacement_pending"], true);
    assert_eq!(
        view["gaps"],
        json!([
            "duty/canon-lt/starting (canon-lt starting duty lacks current verified evidence)",
            "duty/formation-lt/starting (formation-lt starting duty lacks current verified evidence)",
            "duty/orbit-lt/starting (orbit-lt starting duty lacks current verified evidence)",
            "duty/scribe-lt/starting (scribe-lt starting duty lacks current verified evidence)",
            "orbit-lt required duty evidence unavailable",
        ])
    );
    assert!(!view.to_string().contains(bytes.to_str().unwrap()));
    assert!(!view.to_string().contains("private evidence bytes"));
    assert_eq!(
        view["changes"][1]["reason"],
        "preserve original intervention"
    );
    assert_eq!(
        view["changes"][1]["evidence_refs"],
        json!([
            artifact,
            qualified,
            other_group,
            "private-external-reference"
        ])
    );
    let author = status(Some(LIEUTENANT));
    assert_eq!(
        author["changes"][1]["reason"],
        "preserve original intervention"
    );
    assert_eq!(
        author["changes"][1]["evidence_refs"],
        json!([artifact, qualified])
    );
    let other = status(Some(OPENING));
    assert_eq!(other["missed_follow_ups"], json!([]));
    assert!(other["changes"][1]["reason"].is_null());
    assert_eq!(
        other["changes"][1]["evidence_refs"],
        json!([artifact, qualified])
    );
    let repeat = status(None);
    assert_eq!(repeat["changes"], view["changes"]);
    assert_eq!(repeat["revision"], view["revision"]);
    assert_eq!(repeat["gaps"], view["gaps"]);
}

#[test]
fn successor_opening_pins_source_and_exports_verified_evidence_within_scope() {
    use formation_store::contract::handoff::ArchivedHandoffGap;
    use formation_store::contract::{CloseGroup, GroupCloseKind};

    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    let first = home.open("first-order", PLAN);
    assert!(first.get("predecessor").is_none());
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let proof = home.root.path().join("successor-proof.log");
    std::fs::write(&proof, b"artifact body may not appear in an export").unwrap();
    let published = evidence::save(
        &home.path(),
        "g-23",
        "orbit-lt",
        Some(LIEUTENANT),
        &proof,
        None,
    );
    let artifact = published.as_str();
    let evidence = format!("g-23/{artifact}");
    std::fs::remove_file(proof).unwrap();
    write_report(&home, "orbit", LIEUTENANT, "0", Some(&evidence));
    write_summary(&home, "0", &["orbit=1"]);
    let store = HomeStore::open(&home.path()).unwrap();
    let close = |id: &str| {
        let group = GroupId::try_new(id).unwrap();
        store
            .write(|tx| {
                tx.groups().close(
                    &group,
                    &CloseGroup {
                        expected_revision: 1,
                        kind: GroupCloseKind::Verified,
                        actor: Some("general"),
                        reason: "Fixture closure",
                        successors: &[],
                        at: 50,
                        affected_ids: &[],
                        evidence_refs: &[],
                    },
                )
            })
            .unwrap()
            .revision
    };
    let prior_revision = close("g-23");
    let open_as_operator = |id: &str, attempt: &str, from: Option<&str>| {
        let mut command = home.command(None);
        command.args([
            "group",
            "add",
            "--attempt",
            attempt,
            "--scribe-id",
            id,
            "--json",
        ]);
        if let Some(from) = from {
            command.args(["--from", from]);
        }
        support::on_terminal_with_input(command, home.root.path(), PLAN)
    };
    let opened = open_as_operator("g-24", "second-order", None);
    assert!(opened.status.success(), "{}", opened.stderr);
    let opened: Value = serde_json::from_str(&opened.stdout).unwrap();
    let prior = json!({"group":"g-23", "revision":prior_revision, "handoff_available":true});
    assert_eq!(opened["predecessor"], prior);
    let join = |seat, session| {
        home.ok_as(
            Some(session),
            &["mail", "join", seat, "--group", "g-24", "--json"],
            b"",
        )
    };
    join("orbit-lt", "successor-orbit-session");
    join("scribe-lt", "successor-scribe-session");
    let read = ["group", "handoff", "g-23", "--unit", "orbit", "--json"];
    let slate = home.ok_as(Some("successor-orbit-session"), &read, b"");
    assert_eq!(slate["revision"], prior_revision);
    assert_eq!(
        slate["drafts"][0]["evidence"],
        json!([{"group":"g-23", "artifact":artifact}])
    );
    assert_eq!(slate["drafts"].as_array().unwrap().len(), 1);
    home.refused_as(
        Some("successor-scribe-session"),
        &read,
        b"",
        "group_handoff_refused",
    );
    let markdown = home.run_as(
        Some("successor-orbit-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(markdown.status.success(), "{markdown:?}");
    let text = String::from_utf8(markdown.stdout).unwrap();
    assert!(text.contains(&format!("Revision {prior_revision}")));
    assert!(text.contains(&evidence));
    assert!(!text.contains("artifact body may not appear"));
    let goldens = cw_testkit::Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    goldens
        .check(
            "output/group-handoff.md",
            &text.replace(artifact, "ARTIFACT"),
        )
        .unwrap();
    let bytes = home
        .path()
        .join("groups/g-23/artifacts")
        .join(artifact)
        .join("successor-proof.log");
    std::fs::remove_file(&bytes).unwrap();
    let blocked = home.ok_as(Some("successor-orbit-session"), &read, b"");
    assert_eq!(blocked["drafts"][0]["evidence"], json!([]));
    assert_eq!(blocked["gaps"][0]["id"], "handoff-evidence/orbit");
    let missing = home.run_as(
        Some("successor-orbit-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(missing.status.success(), "{missing:?}");
    let text = String::from_utf8(missing.stdout).unwrap();
    assert!(text.contains("handoff-evidence/orbit"));
    assert!(!text.contains(&evidence));
    assert!(!text.contains("artifact body may not appear"));
    let denied = home.run_as(
        Some("successor-scribe-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(!denied.status.success(), "{denied:?}");
    assert!(denied.stdout.is_empty(), "{denied:?}");
    let source = GroupId::try_new("g-23").unwrap();
    let snapshot = store.read().unwrap();
    let archive = snapshot
        .group(&source)
        .unwrap()
        .handoff_archive()
        .unwrap()
        .unwrap();
    assert_eq!(archive.revision, prior_revision);
    assert_eq!(archive.drafts[0].evidence.len(), 1);
    drop(snapshot);

    // A second, independent lineage only creates ambiguity for a new opening.
    home.ok(
        &[
            "group",
            "add",
            "--attempt",
            "independent",
            "--scribe-id",
            "g-25",
            "--json",
        ],
        PLAN,
    );
    let incomplete_id = GroupId::try_new("g-25").unwrap();
    store
        .write(|tx| {
            tx.groups().close_with_handoff_gaps(
                &incomplete_id,
                &CloseGroup {
                    expected_revision: 1,
                    kind: GroupCloseKind::Incomplete,
                    actor: Some("general"),
                    reason: "Fixture gap",
                    successors: &["orbit-lt".to_owned()],
                    at: 51,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
                &[
                    ArchivedHandoffGap {
                        id: "handoff/orbit".to_owned(),
                        successor: "orbit-lt".to_owned(),
                    },
                    ArchivedHandoffGap {
                        id: "duty/orbit-lt/closing".to_owned(),
                        successor: "orbit-lt".to_owned(),
                    },
                    ArchivedHandoffGap {
                        id: "duty/scribe-lt/closing".to_owned(),
                        successor: "orbit-lt".to_owned(),
                    },
                ],
            )
        })
        .unwrap();
    let resumed = open_as_operator("g-24", "second-order", None);
    assert!(resumed.status.success(), "{}", resumed.stderr);
    let resumed: Value = serde_json::from_str(&resumed.stdout).unwrap();
    assert_eq!(resumed["predecessor"], prior);
    let ambiguous = open_as_operator("g-26", "third-order", None);
    assert!(!ambiguous.status.success());
    assert!(ambiguous.stderr.contains("multiple closed groups match"));
    let selected = open_as_operator("g-26", "third-order", Some("g-25"));
    assert!(selected.status.success(), "{}", selected.stderr);
    let selected: Value = serde_json::from_str(&selected.stdout).unwrap();
    assert_eq!(
        selected["predecessor"],
        json!({"group":"g-25","revision":2,"handoff_available":true})
    );
    let mut human = home.command(None);
    human.args([
        "group",
        "add",
        "--attempt",
        "third-order",
        "--scribe-id",
        "g-26",
    ]);
    let human = support::on_terminal_with_input(human, home.root.path(), PLAN);
    assert!(human.status.success(), "{}", human.stderr);
    assert!(
        human
            .stdout
            .contains("predecessor g-25 at revision 2  handoff available")
    );
    home.ok_as(
        Some("successor-incomplete-session"),
        &["mail", "join", "orbit-lt", "--group", "g-26", "--json"],
        b"",
    );
    let incomplete = home.ok_as(
        Some("successor-incomplete-session"),
        &["group", "handoff", "g-25", "--unit", "orbit", "--json"],
        b"",
    );
    assert_eq!(incomplete["closure"]["kind"], "incomplete");
    assert_eq!(incomplete["closure"]["successors"], json!(["orbit-lt"]));
    assert_eq!(
        incomplete["gaps"],
        json!([
            {"id":"handoff/orbit","message":"accepted at incomplete close",
             "successor":"orbit-lt"},
            {"id":"duty/orbit-lt/closing","message":"accepted at incomplete close",
             "successor":"orbit-lt"}
        ])
    );
    let markdown = home.run_as(
        Some("successor-incomplete-session"),
        &["group", "handoff", "g-25", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(markdown.status.success(), "{markdown:?}");
    let text = String::from_utf8(markdown.stdout).unwrap();
    assert!(text.contains("`duty/orbit-lt/closing` accepted at incomplete close by `orbit-lt`"));
    assert!(!text.contains("duty/scribe-lt/closing"));

    legacy_room::closed(&home.path().join("rooms/legacy-prior"), true);
    let legacy = open_as_operator("g-27", "from-legacy", Some("legacy-prior"));
    assert!(legacy.status.success(), "{}", legacy.stderr);
    let legacy: Value = serde_json::from_str(&legacy.stdout).unwrap();
    assert_eq!(
        legacy["predecessor"],
        json!({"group":"legacy-prior","revision":null,"handoff_available":false})
    );
    home.ok_as(
        Some("legacy-successor-session"),
        &["mail", "join", "orbit-lt", "--group", "g-27", "--json"],
        b"",
    );
    let legacy = home.ok_as(
        Some("legacy-successor-session"),
        &["group", "handoff", "legacy-prior", "--json"],
        b"",
    );
    assert_eq!(legacy["gaps"][0]["id"], "handoff-unavailable");
}

#[test]
fn group_list_keeps_last_seen_after_terminal_unbind_rebind_and_mail_leave() {
    let claude_prompt = |home: &Home, session: &str| {
        let mut hook = home.command(None);
        hook.env("CLAUDE_CODE_SESSION_ID", session).args([
            "hook",
            "--provider",
            "claude",
            "--event",
            "user-prompt",
        ]);
        let input = json!({
            "session_id": session,
            "hook_event_name": "UserPromptSubmit",
            "prompt": "Check the build.",
            "cwd": "/project",
        });
        let out =
            support::output_with_input(&mut hook, home.root.path(), input.to_string().as_bytes());
        assert!(out.status.success(), "{session}: {out:?}");
    };
    let join_claude = |home: &Home, seat: &str, session: &str| {
        let mut command = home.command(None);
        command
            .env("CLAUDE_CODE_SESSION_ID", session)
            .args(["mail", "join", seat, "--group", "g-23", "--json"]);
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{seat}: {out:?}");
    };
    let terminal_ok = |home: &Home, args: &[&str]| -> Value {
        let mut command = home.command(None);
        command.args(args);
        let out = support::on_terminal(command);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    };
    let group_last_seen = |home: &Home| -> Value {
        home.groups()
            .into_iter()
            .find(|group| group["id"] == "g-23")
            .unwrap()["last_seen"]
            .clone()
    };
    let group_table_last_seen = |home: &Home| -> Option<String> {
        let mut command = home.command(None);
        command.args(["group", "list"]);
        let out = support::on_terminal_sized(command, 200);
        assert!(out.status.success(), "{}", out.stderr);
        let header = out
            .stdout
            .lines()
            .find(|line| line.starts_with("GROUP"))
            .unwrap_or_else(|| panic!("missing header in:\n{}", out.stdout));
        let col = header.find("LAST SEEN")?;
        let row = out
            .stdout
            .lines()
            .find(|line| line.starts_with("g-23 "))
            .unwrap_or_else(|| panic!("missing g-23 row in:\n{}", out.stdout));
        let cell = row.get(col..).unwrap_or("").trim();
        (!cell.is_empty() && cell != "-").then(|| cell.to_owned())
    };
    let assert_seat_away = |home: &Home, seat: &str, msg_id: &str| {
        let who = terminal_ok(home, &["mail", "who", "--group", "g-23", "--json"]);
        let row = who["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == seat)
            .unwrap_or_else(|| panic!("missing {seat} in {who}"));
        assert_eq!(row["held"], false, "{seat}: {row}");
        assert_eq!(row["recipient_state"], "away", "{seat}: {row}");
        assert_eq!(row["seen"], Value::Null, "{seat}: {row}");

        let sent = terminal_ok(
            home,
            &[
                "mail",
                "send",
                seat,
                "--group",
                "g-23",
                "--id",
                msg_id,
                "--body",
                "Status check.",
                "--json",
            ],
        );
        assert_eq!(sent["held"], false, "{seat}: {sent}");
        assert_eq!(sent["recipient_state"], "away", "{seat}: {sent}");
        assert_eq!(sent["recipient_seen"], Value::Null, "{seat}: {sent}");
    };

    // 1. Terminal unbind (`mail join` with no session) keeps `group list` LAST SEEN.
    let unbind_home = Home::new();
    unbind_home.open("last-seen-unbind", PLAN);
    join_claude(&unbind_home, "0-colonel", "claude-unbind-1");
    claude_prompt(&unbind_home, "claude-unbind-1");
    let before = group_last_seen(&unbind_home);
    assert!(before.is_string(), "{before}");
    let before_cell = group_table_last_seen(&unbind_home);
    assert!(before_cell.is_some());

    let unbound = terminal_ok(
        &unbind_home,
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
    );
    assert_eq!(unbound["rebound"], true, "{unbound}");
    assert_eq!(group_last_seen(&unbind_home), before);
    assert_eq!(group_table_last_seen(&unbind_home), before_cell);
    assert_seat_away(&unbind_home, "0-colonel", "after-terminal-unbind");

    // 2. Session replacement keeps the recent activity even when another seat was active earlier.
    let rebind_home = Home::new();
    rebind_home.open("last-seen-rebind", PLAN);
    join_claude(&rebind_home, "orbit-lt", "claude-older-1");
    claude_prompt(&rebind_home, "claude-older-1");
    rebind_home.sql(
        "UPDATE group_seat SET seen = seen - 7200 WHERE group_id = 'g-23' AND name = 'orbit-lt';",
    );
    join_claude(&rebind_home, "0-colonel", "claude-rebind-1");
    claude_prompt(&rebind_home, "claude-rebind-1");
    let recent = group_last_seen(&rebind_home);
    assert!(recent.is_string(), "{recent}");
    let recent_cell = group_table_last_seen(&rebind_home);
    assert!(recent_cell.is_some());

    join_claude(&rebind_home, "0-colonel", "claude-rebind-2");
    assert_eq!(group_last_seen(&rebind_home), recent);
    assert_eq!(group_table_last_seen(&rebind_home), recent_cell);
    assert_seat_away(&rebind_home, "0-colonel", "after-session-rebind");

    // Once the replacement occupant is active, per-seat presence returns.
    claude_prompt(&rebind_home, "claude-rebind-2");
    let who_after = terminal_ok(&rebind_home, &["mail", "who", "--group", "g-23", "--json"]);
    let colonel = who_after["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "0-colonel")
        .unwrap();
    assert_eq!(colonel["held"], true, "{colonel}");
    assert!(colonel["seen"].is_string(), "{colonel}");
    assert!(
        group_last_seen(&rebind_home).as_str().unwrap() >= recent.as_str().unwrap(),
        "expected last_seen >= {recent}"
    );

    // 3. `mail leave` on an unrostered seat keeps `group list` LAST SEEN.
    let leave_home = Home::new();
    leave_home.open("last-seen-leave", PLAN);
    join_claude(&leave_home, "stray-helper", "claude-leave-1");
    claude_prompt(&leave_home, "claude-leave-1");
    let before_leave = group_last_seen(&leave_home);
    assert!(before_leave.is_string(), "{before_leave}");
    let before_leave_cell = group_table_last_seen(&leave_home);
    assert!(before_leave_cell.is_some());

    let mut leave = leave_home.command(None);
    leave
        .env("CLAUDE_CODE_SESSION_ID", "claude-leave-1")
        .args(["mail", "leave", "--group", "g-23", "--json"]);
    let left = support::output_with_input(&mut leave, leave_home.root.path(), b"");
    assert!(left.status.success(), "{left:?}");
    assert_eq!(group_last_seen(&leave_home), before_leave);
    assert_eq!(group_table_last_seen(&leave_home), before_leave_cell);
    assert_seat_away(&leave_home, "stray-helper", "after-mail-leave");

    // 4. Leaving or unbinding a seat that was never active still reports null / no LAST SEEN.
    let quiet_home = Home::new();
    quiet_home.open("last-seen-quiet", PLAN);
    join_claude(&quiet_home, "stray-quiet", "claude-quiet-1");
    let mut quiet_leave = quiet_home.command(None);
    quiet_leave
        .env("CLAUDE_CODE_SESSION_ID", "claude-quiet-1")
        .args(["mail", "leave", "--group", "g-23", "--json"]);
    let quiet_left = support::output_with_input(&mut quiet_leave, quiet_home.root.path(), b"");
    assert!(quiet_left.status.success(), "{quiet_left:?}");
    assert_eq!(group_last_seen(&quiet_home), Value::Null);
    assert_eq!(group_table_last_seen(&quiet_home), None);
}

#[test]
fn closing_duties_follow_seats_that_joined_and_skip_a_planned_retirement() {
    for verified_before_release in [false, true] {
        let home = Home::new();
        home.write_duty(b"[duty.global]\n[duty.major]\nclosing=\"Finish work\"\n");
        let plan = edited(|plan| {
            plan["units"]
                .as_array_mut()
                .unwrap()
                .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
            plan["advisors"] = json!(
                ["never", "unbound", "retired"]
                    .map(|id| json!({"id": id, "rank": "major", "subject": id}))
            );
        });
        home.open("closing-participation", &plan);
        home.join("0-colonel", OPENING);
        home.join("orbit-lt", LIEUTENANT);
        let evidence = home.root.path().join("closing-evidence.txt");
        std::fs::write(&evidence, b"finished").unwrap();
        for seat in ["0-maj-unbound", "0-maj-retired"] {
            let session = format!("{seat}-session");
            home.join(seat, &session);
            if !verified_before_release {
                continue;
            }
            let mut duty = vec![
                "duty",
                "report",
                seat,
                "--group",
                "g-23",
                "--phase",
                "closing",
                "--generation",
                "1",
                "--reason",
                "finished",
                "--json",
            ];
            duty.extend(["--evidence-file", evidence.to_str().unwrap()]);
            home.ok_as(Some(&session), &duty, b"");
            duty[1] = "verify";
            duty.truncate(duty.len() - 2);
            home.ok_as(Some(OPENING), &duty, b"");
        }
        let mut unbind = home.command(None);
        unbind.args(["mail", "join", "0-maj-unbound", "--group", "g-23", "--json"]);
        let unbound = support::on_terminal(unbind);
        assert!(unbound.status.success(), "{}", unbound.stderr);
        for seat in ["0-maj-never", "0-maj-retired"] {
            home.ok(
                &[
                    "roster",
                    "retire",
                    seat,
                    "--group",
                    "g-23",
                    "--confirm",
                    "--json",
                ],
                b"",
            );
        }
        write_report(&home, "orbit", LIEUTENANT, "0", None);
        write_summary(&home, "0", &["orbit=1"]);

        let revision = home.show("g-23")["revision"].as_u64().unwrap();
        let suspended = home.ok(
            &[
                "group",
                "update",
                "g-23",
                "--revision",
                &revision.to_string(),
                "--suspend",
                "--json",
            ],
            b"",
        );
        let owed = ["0-maj-retired", "0-maj-unbound"];
        let gaps = suspended["closing_duty_gaps"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut gaps = gaps
            .iter()
            .map(|gap| gap.as_str().unwrap().split(' ').next().unwrap())
            .collect::<Vec<_>>();
        gaps.sort_unstable();
        let expected = owed.map(|seat| format!("duty/{seat}/closing"));
        if verified_before_release {
            assert!(gaps.is_empty(), "{suspended}");
        } else {
            assert_eq!(gaps, expected, "{suspended}");
        }

        let revision = revision + 1;
        let receipt = json!({
            "admission_fence": {"id": "close-fence", "owner": "external-owner"},
            "reconciled": true, "active_writers": [], "evidence": [], "outstanding": [],
        })
        .to_string();
        let inventory = save_close_fixture(
            &home,
            "participation-inventory",
            OPENING,
            revision,
            receipt.as_bytes(),
        );
        let closed = close_at_revision(&home, inventory["artifact_id"].as_str().unwrap(), revision);
        if verified_before_release {
            assert_eq!(closed.unwrap()["closure"]["kind"], "verified");
        } else {
            let error = closed.unwrap_err();
            let message = error["message"].as_str().unwrap();
            for gap in &expected {
                assert!(message.contains(gap), "{error}");
            }
            assert!(!message.contains("duty/0-maj-never"), "{error}");
        }
    }
}

#[test]
fn duty_gaps_are_visible_before_and_during_close() {
    let home = Home::new();
    home.write_duty(
        b"[duty.global]\n[duty.lieutenant]\nstarting=\"Start work\"\nclosing=\"Finish work\"\n",
    );
    home.open("duty-gap-visibility", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let status = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    assert!(
        status["gaps"]
            .to_string()
            .contains("duty/orbit-lt/starting"),
        "{status}"
    );
    let text = home.run_as(Some(OPENING), &["status", "--group", "g-23"], b"");
    assert!(String::from_utf8_lossy(&text.stdout).contains("duty/orbit-lt/starting"));
    let evidence = home.root.path().join("start-evidence.txt");
    std::fs::write(&evidence, b"started").unwrap();
    let mut duty = vec![
        "duty",
        "report",
        "orbit-lt",
        "--group",
        "g-23",
        "--phase",
        "starting",
        "--generation",
        "1",
        "--reason",
        "started",
        "--json",
    ];
    duty.extend(["--evidence-file", evidence.to_str().unwrap()]);
    home.ok_as(Some(LIEUTENANT), &duty, b"");
    let unverified = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    assert!(
        unverified["gaps"]
            .to_string()
            .contains("duty/orbit-lt/starting")
    );
    duty[1] = "verify";
    duty.truncate(duty.len() - 2);
    home.ok_as(Some(OPENING), &duty, b"");
    let verified = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    assert!(
        !verified["gaps"]
            .to_string()
            .contains("duty/orbit-lt/starting")
    );
    let suspend = home.ok(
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
    assert!(
        suspend["closing_duty_gaps"]
            .to_string()
            .contains("duty/orbit-lt/closing"),
        "{suspend}"
    );
    let receipt = json!({
        "admission_fence": {"id": "f", "owner": "o"}, "reconciled": true,
        "active_writers": [], "evidence": [], "outstanding": [],
    })
    .to_string();
    let inventory = save_close_fixture(&home, "gap-inventory", OPENING, 2, receipt.as_bytes());
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let (reader, _) = store
        .write_group(&id, |tx| {
            tx.watch_reader().register("orbit-lt", 1234, 1, i64::MAX)
        })
        .unwrap();
    let close = [
        "group",
        "close",
        "g-23",
        "--revision",
        "2",
        "--inventory",
        inventory["artifact_id"].as_str().unwrap(),
        "--confirm",
        "--json",
    ];
    let output = home.run_as(Some(OPENING), &close, b"");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(
        error.contains("leases are still live") && error.contains("duty/orbit-lt/closing"),
        "{error}"
    );
    home.sql("DROP TRIGGER group_duty_snapshot_no_update;");
    let unreadable = concat!(
        "UPDATE group_duty_snapshot SET text = '[broken', ",
        "digest = 'sha256:af035063bb96e3848cd647faef081c579c0648bae24a80f9ae2a633935da83c2' ",
        "WHERE group_id = 'g-23';",
    );
    let cases = [
        (
            "UPDATE group_duty_snapshot SET digest = 'corrupt' WHERE group_id = 'g-23';",
            "pinned duties failed integrity verification",
        ),
        (unreadable, "pinned duties are unreadable"),
    ];
    for (statement, _) in cases {
        home.sql(statement);
        let output = home.run_as(Some(OPENING), &close, b"");
        assert!(!output.status.success(), "{statement}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "group_close_refused", "{error}");
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains("leases are still live") && message.contains("duty gaps unavailable"),
            "{message}"
        );
    }
    store
        .write_group(&id, |tx| tx.watch_reader().leave(reader, 1))
        .unwrap();
    for (statement, expected) in cases {
        home.sql(statement);
        let output = home.run_as(Some(OPENING), &close, b"");
        assert!(!output.status.success(), "{statement}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "group_close_refused", "{error}");
        assert!(
            error["error"].as_str().unwrap().contains(expected),
            "{error}"
        );
    }
}

#[test]
fn starting_duty_reminders_skip_retired_and_keep_current_seats() {
    let home = Home::new();
    home.write_duty(
        concat!(
            "[duty.global]\n[duty.lieutenant]\nstarting=\"Start work\"\n",
            "closing=\"Finish work\"\n[duty.sergeant]\nstarting=\"Start work\"\n",
            "closing=\"Finish work\"\n"
        )
        .as_bytes(),
    );
    home.open("starting-duty-current-seats", PLAN);
    home.join("0-colonel", OPENING);
    // Unverified incumbent: joined, with no verified starting evidence.
    home.join("orbit-lt", LIEUTENANT);
    // Active unjoined: its session moved to another seat in the group, so a seat row
    // remains without a session.
    home.join("formation-lt", "formation-lt-session");
    home.join("0-maj-architecture", "formation-lt-session");
    // Retired after joining.
    home.join("orbit-sgt-1", "orbit-sgt-session");
    home.ok(
        &[
            "roster",
            "retire",
            "orbit-sgt-1",
            "--group",
            "g-23",
            "--confirm",
            "--json",
        ],
        b"",
    );
    // Retired while still planned, with no session.
    home.ok(
        &[
            "roster",
            "retire",
            "scribe-lt",
            "--group",
            "g-23",
            "--confirm",
            "--json",
        ],
        b"",
    );
    // `canon-lt` stays planned and assignable, with no seat row.

    let status = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    let gaps = status["gaps"].to_string();
    for kept in [
        "duty/orbit-lt/starting",
        "duty/formation-lt/starting",
        "duty/canon-lt/starting",
    ] {
        assert!(gaps.contains(kept), "missing {kept}: {status}");
    }
    for retired in ["duty/orbit-sgt-1/starting", "duty/scribe-lt/starting"] {
        assert!(!gaps.contains(retired), "retired {retired}: {status}");
    }
    let text = home.run_as(Some(OPENING), &["status", "--group", "g-23"], b"");
    assert!(text.status.success(), "{text:?}");
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("duty/orbit-lt/starting"), "{stdout}");
    assert!(!stdout.contains("duty/scribe-lt/starting"), "{stdout}");
    assert!(!stdout.contains("duty/orbit-sgt-1/starting"), "{stdout}");
}

#[test]
fn suspend_checks_retained_closing_duty_bytes() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n[duty.lieutenant]\nclosing=\"Finish work\"\n");
    home.open("duty-closing-bytes", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let proof = home.root.path().join("closing-evidence.txt");
    std::fs::write(&proof, b"finished").unwrap();
    let mut duty = vec![
        "duty",
        "report",
        "orbit-lt",
        "--group",
        "g-23",
        "--phase",
        "closing",
        "--generation",
        "1",
        "--reason",
        "finished",
        "--json",
    ];
    duty.extend(["--evidence-file", proof.to_str().unwrap()]);
    let report = home.ok_as(Some(LIEUTENANT), &duty, b"");
    duty[1] = "verify";
    duty.truncate(duty.len() - 2);
    home.ok_as(Some(OPENING), &duty, b"");

    let artifact = report["artifact"].as_str().unwrap();
    let stored = home
        .path()
        .join("groups/g-23/artifacts")
        .join(artifact)
        .join("closing-evidence.txt");
    let gap = format!(
        "duty/orbit-lt/closing (orbit-lt closing duty evidence g-23/{artifact} is unavailable \
         or failed integrity checks)"
    );
    let suspend = |session, revision: &str, json: bool| {
        let mut args = vec![
            "group",
            "update",
            "g-23",
            "--revision",
            revision,
            "--suspend",
        ];
        if json {
            args.push("--json");
        }
        let out = home.run_as(session, &args, b"");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let resume = |revision: &str| {
        home.ok(
            &[
                "group",
                "update",
                "g-23",
                "--revision",
                revision,
                "--resume",
                "--json",
            ],
            b"",
        );
    };

    let intact: Value = serde_json::from_str(&suspend(Some(OPENING), "1", true)).unwrap();
    assert!(intact.get("closing_duty_gaps").is_none(), "{intact}");
    resume("2");

    std::fs::remove_file(&stored).unwrap();
    let missing: Value = serde_json::from_str(&suspend(Some(OPENING), "3", true)).unwrap();
    assert_eq!(missing["closing_duty_gaps"], json!([gap]));
    assert_eq!(missing["status"], "suspended");
    resume("4");
    let text = suspend(None, "5", false);
    assert!(text.contains(&format!("closing gap  {gap}\n")), "{text}");
    resume("6");

    std::fs::write(&stored, b"tampered").unwrap();
    std::fs::set_permissions(&stored, std::fs::Permissions::from_mode(0o400)).unwrap();
    let tampered: Value = serde_json::from_str(&suspend(None, "7", true)).unwrap();
    assert_eq!(tampered["closing_duty_gaps"], json!([gap]));
}
