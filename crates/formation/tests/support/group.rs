//! Shared homes, plans and host fixtures for group CLI tests.
#![allow(dead_code, reason = "each group suite uses a subset of the fixtures")]

use cw_testkit::TempRoot;
use formation_store::contract::{GroupChangeKind, SeatStart};
use formation_store::{GroupId, HomeStore};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::{evidence, support};

pub(super) const PLAN: &[u8] = include_bytes!("../../../../examples/plan.json");

pub(super) const DUTY: &[u8] = include_bytes!("../../../../examples/duty.toml");

/// The session that holds `orbit-lt` once it joins.
pub(super) const LIEUTENANT: &str = "orbit-lt-session";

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
pub(super) const OPENING: &str = "claude-opening";

/// Seats in the four-repo order the opening order lists, colonel and major first.
pub(super) const ORDER: [&str; 8] = [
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
pub(super) struct Home {
    pub(super) root: TempRoot,
}

impl Home {
    pub(super) fn new() -> Self {
        let home = Self {
            root: TempRoot::new("FORMATION").unwrap(),
        };
        home.write_duty(DUTY);
        home
    }

    pub(super) fn path(&self) -> PathBuf {
        self.root.home().join(".formation")
    }

    pub(super) fn write_duty(&self, bytes: &[u8]) {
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

    pub(super) fn command(&self, session: Option<&str>) -> Command {
        self.command_for(Path::new(env!("CARGO_BIN_EXE_formation")), session)
    }

    pub(super) fn command_for(&self, binary: &Path, session: Option<&str>) -> Command {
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

    pub(super) fn run_as(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Output {
        let mut command = self.command(session);
        command.args(args);
        support::output_with_input(&mut command, self.root.path(), input)
    }

    pub(super) fn run(&self, args: &[&str], input: &[u8]) -> Output {
        self.run_as(None, args, input)
    }

    pub(super) fn ok_as(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Value {
        let out = self.run_as(session, args, input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        support::hook::assert_diagnostics(&out, args, session.is_some());
        serde_json::from_slice(&out.stdout).unwrap()
    }

    pub(super) fn ok(&self, args: &[&str], input: &[u8]) -> Value {
        self.ok_as(None, args, input)
    }

    pub(super) fn refused_as(
        &self,
        session: Option<&str>,
        args: &[&str],
        input: &[u8],
        code: &str,
    ) -> i32 {
        let out = self.run_as(session, args, input);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}: {error}");
        out.status.code().unwrap()
    }

    pub(super) fn refused(&self, args: &[&str], input: &[u8], code: &str) -> i32 {
        self.refused_as(None, args, input, code)
    }

    pub(super) fn open(&self, attempt: &str, input: &[u8]) -> Value {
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

    pub(super) fn groups(&self) -> Vec<Value> {
        let out = self.run(&["group", "list", "--json"], b"");
        assert!(out.status.success(), "{out:?}");
        let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
        listed["groups"].as_array().unwrap().clone()
    }

    pub(super) fn show(&self, group: &str) -> Value {
        self.ok(&["group", "show", group, "--json"], b"")
    }

    pub(super) fn join(&self, seat: &str, session: &str) {
        self.ok_as(
            Some(session),
            &["mail", "join", seat, "--group", "g-23", "--json"],
            b"",
        );
    }

    /// Run one statement against `formation.sqlite3` through Python's sqlite3 module, as an
    /// outside writer would, to inject or clear a fault deterministically.
    pub(super) fn sql(&self, statement: &str) {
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
    pub(super) fn assert_only_the_database(&self) {
        let home = self.path();
        for absent in ["rooms", "sessions", "groups", "seats"] {
            assert!(!home.join(absent).exists(), "{absent} was created");
        }
    }
}

impl Home {
    /// Install the fake adapters and register the opening chat's session with the claude host.
    pub(super) fn install_fake_hosts(&self) {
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

    pub(super) fn fake_dir(&self) -> PathBuf {
        self.root.home().join("fake-host")
    }

    /// Steer the fake host with one control file.
    pub(super) fn steer(&self, name: &str, contents: &str) {
        std::fs::write(self.fake_dir().join(name), contents).unwrap();
    }

    pub(super) fn unsteer(&self, name: &str) {
        std::fs::remove_file(self.fake_dir().join(name)).unwrap();
    }

    /// Every host request so far, as `op|seat|provider|model=..|effort=..|workspace=..|title=..`.
    pub(super) fn ledger(&self) -> Vec<String> {
        std::fs::read_to_string(self.fake_dir().join("ledger"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn requests(&self, op: &str, seat: &str) -> Vec<String> {
        let prefix = format!("{op}|{seat}|");
        self.ledger()
            .into_iter()
            .filter(|line| line.starts_with(&prefix))
            .collect()
    }

    /// Open the staffed order as g-23 and join the colonel from the opening chat.
    pub(super) fn open_staffed(&self) {
        self.install_fake_hosts();
        self.open("opening-1", &staffed_plan());
        self.join("0-colonel", OPENING);
    }

    pub(super) fn start_as(&self, session: Option<&str>, extra: &[&str]) -> Value {
        let mut args = vec!["group", "start", "g-23", "--json"];
        args.extend_from_slice(extra);
        self.ok_as(session, &args, b"")
    }

    pub(super) fn start(&self) -> Value {
        self.start_as(None, &[])
    }

    pub(super) fn hook_delivers(&self, session: &str) -> bool {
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
    pub(super) fn assert_no_pointer_or_lock_files(&self) {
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

/// The example plan changed by `edit`.
pub(super) fn edited(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut plan: Value = serde_json::from_slice(PLAN).unwrap();
    edit(&mut plan);
    serde_json::to_vec(&plan).unwrap()
}

pub(super) fn history_kinds(home: &Path) -> Vec<GroupChangeKind> {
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

pub(super) fn seat_json<'a>(staffing: &'a Value, name: &str) -> &'a Value {
    staffing["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == name)
        .unwrap()
}

pub(super) fn stored_starts(home: &Path) -> Vec<SeatStart> {
    let store = HomeStore::open(home).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    group.seat_starts().unwrap()
}

pub(super) fn stored_start<'a>(starts: &'a [SeatStart], name: &str) -> &'a SeatStart {
    starts.iter().find(|start| start.seat == name).unwrap()
}

/// The example opening order with a provider, model and effort for every commander.
pub(super) fn staffed_plan() -> Vec<u8> {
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

pub(super) fn write_report(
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

pub(super) fn write_summary(home: &Home, revision: &str, reviewed: &[&str]) -> Value {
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

pub(super) fn save_close_fixture(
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
