//! Public CLI integration tests for `formation unit add|retire`.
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
#[allow(dead_code, reason = "shared test support helpers")]
mod support;

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const PLAN: &[u8] = include_bytes!("../../../examples/plan.json");

const DUTY: &[u8] = include_bytes!("../../../examples/duty.toml");

/// A command line, and its `outcome` or the code and text of its refusal.
type GateRow = (String, Result<&'static str, (&'static str, &'static str)>);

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

    fn run_v2_human(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> String {
        let mut command = self.command(session);
        command.env("FORMATION_FORMAT", "human").args(args);
        let out = support::output_with_input(&mut command, self.root.path(), input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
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

    fn open_plan(&self, group_id: &str, attempt: &str, plan: &[u8]) -> Value {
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
            plan,
        )
    }

    fn join(&self, group_id: &str, seat: &str, session: &str) -> Value {
        self.ok(
            Some(session),
            &["mail", "join", seat, "--group", group_id, "--json"],
            b"",
        )
    }

    /// Audit events of the seat and unit commands, oldest first.
    fn structural_audit(&self) -> Vec<Value> {
        let mut python = self.root.command("python3");
        python
            .args([
                "-c",
                "import sqlite3 as s,sys,json; print(json.dumps([json.loads(r[0]) for r in \
                 s.connect(sys.argv[1]).execute('SELECT event FROM group_audit ORDER BY seq')]))",
            ])
            .arg(self.path().join("formation.sqlite3"));
        let out = support::output_with_input(&mut python, self.root.path(), b"");
        assert!(out.status.success(), "{out:?}");
        let events: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        events
            .into_iter()
            .filter(|event| {
                let command = event["command"].as_str().unwrap();
                command.starts_with("roster ") || command.starts_with("unit ")
            })
            .collect()
    }

    /// Writes to the home database, for a stored state that no command produces.
    fn seed(&self, sql: &str) {
        let mut python = self.root.command("python3");
        python
            .args([
                "-c",
                "import sqlite3 as s,sys; c=s.connect(sys.argv[1]); c.executescript(sys.argv[2]); \
                 c.commit()",
            ])
            .arg(self.path().join("formation.sqlite3"))
            .arg(sql);
        let out = support::output_with_input(&mut python, self.root.path(), b"");
        assert!(out.status.success(), "{out:?}");
    }

    fn assert_no_seat_folders(&self) {
        let dir = self.path();
        assert!(!dir.join("rooms").exists(), "legacy rooms/ must not exist");
        assert!(
            !dir.join("sessions").exists(),
            "legacy sessions/ must not exist"
        );
        assert!(!dir.join("seats").exists(), "seats/ must not exist");
        let groups_dir = dir.join("groups");
        if groups_dir.exists() {
            for entry in std::fs::read_dir(&groups_dir).unwrap() {
                let path = entry.unwrap().path();
                assert!(
                    !path.join("seats").exists(),
                    "group seat folder must not exist at {}",
                    path.display()
                );
            }
        }
    }
}

fn minimal_battalion_plan() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" }
        ]
    }))
    .unwrap()
}

fn company_plan() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "scribe",
                "kind": "platoon",
                "parent": "tools",
                "repo": "scribe",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "canon",
                "kind": "platoon",
                "parent": "tools",
                "repo": "canon",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap()
}

// The guards are shared; the wording of these refusals belongs to each command surface.
#[test]
fn shared_guards_refuse_in_each_command_surface_wording() {
    let home = Home::new();
    home.open_plan("g-29", "att-open-29", &company_plan());
    home.join("g-29", "0-colonel", "sess-colonel");
    home.join("g-29", "scribe-lt", "sess-scribe-lt");

    let seat_add = "roster add helper --rank sergeant --reports-to scribe-lt --group g-29 --json";
    let unit_add = "unit add platoon orbit --provider codex --mode defend --group g-29 --json";
    let refused = |session: &str, command: &str, code: &str, message: &str| {
        let args: Vec<&str> = command.split(' ').collect();
        let out = home.run(Some(session), &args, b"");
        assert!(!out.status.success(), "{command}: {out:?}");
        assert!(out.stdout.is_empty(), "{command}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{command}: {error}");
        assert_eq!(error["error"], message, "{command}: {error}");
    };

    refused(
        "sess-colonel",
        &seat_add.replace("helper", "lieutenant"),
        "reserved_id",
        "seat ID `lieutenant` is reserved; use a stable instance ID such as `orbit-sgt-1`",
    );
    refused(
        "sess-colonel",
        &format!("{unit_add} --seat lieutenant"),
        "reserved_id",
        "seat ID `lieutenant` is reserved; use a stable instance ID such as `orbit-sgt-2`",
    );
    refused(
        "sess-colonel",
        &format!("{seat_add} --unit squad"),
        "reserved_id",
        "unit ID `squad` is reserved for a unit kind definition",
    );
    refused(
        "sess-colonel",
        &unit_add.replace("orbit", "squad"),
        "reserved_id",
        "unit ID `squad` is reserved and cannot be used for a deployed instance",
    );
    refused(
        "sess-scribe-lt",
        seat_add,
        "colonel_required",
        "this session holds seat `scribe-lt` in group `g-29`; only a seat with rank `colonel` or \
         the general changes membership in group `g-29`",
    );
    refused(
        "sess-scribe-lt",
        unit_add,
        "colonel_required",
        "this session holds seat `scribe-lt` in group `g-29`; only the colonel or the general \
         changes units in group `g-29`",
    );

    let shown = home.ok(None, &["group", "show", "--group", "g-29", "--json"], b"");
    let revision = shown["revision"].as_u64().unwrap().to_string();
    home.ok(
        Some("sess-colonel"),
        &[
            "group",
            "update",
            "g-29",
            "--revision",
            &revision,
            "--suspend",
            "--reason",
            "hold",
            "--json",
        ],
        b"",
    );
    refused(
        "sess-colonel",
        seat_add,
        "group_state",
        "group `g-29` is suspended and takes no new assignments",
    );
    refused(
        "sess-colonel",
        unit_add,
        "group_state",
        "group `g-29` is suspended and takes no new unit assignments",
    );

    let shown = home.ok(None, &["group", "show", "--group", "g-29", "--json"], b"");
    let revision = shown["revision"].as_u64().unwrap().to_string();
    let apply = [
        "group",
        "apply",
        "--group",
        "g-29",
        "--revision",
        &revision,
        "--json",
    ];
    let out = home.run(Some("sess-colonel"), &apply, &company_plan());
    assert!(!out.status.success(), "{out:?}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "group_state", "{error}");
    assert_eq!(
        error["error"],
        format!(
            "group g-29 is suspended and takes no new assignments; resume it with \
             `formation group update g-29 --resume --revision {revision}`"
        )
    );
}

#[test]
fn attack_and_defend_platoon_creation_colonel_authority_and_replay() {
    let home = Home::new();
    home.open_plan("g-30", "att-open-30", &minimal_battalion_plan());
    home.join("g-30", "0-colonel", "sess-colonel");

    // Colonel adds an attack platoon: creates one LT and one initial sergeant.
    let orbit = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "platoon",
            "orbit",
            "--provider",
            "codex",
            "--mode",
            "attack",
            "--reason",
            "staff orbit delivery",
            "--group",
            "g-30",
            "--json",
        ],
        b"",
    );
    assert_eq!(orbit["outcome"], "created");
    assert_eq!(orbit["unit"], "orbit");
    assert_eq!(orbit["kind"], "platoon");
    assert_eq!(orbit["parent"], "hq");
    assert_eq!(orbit["repo"], "orbit");
    assert_eq!(orbit["provider"], "codex");
    assert_eq!(orbit["mode"], "attack");
    assert_eq!(orbit["commander"], "orbit-lt");
    assert_eq!(orbit["initial_squad"], "orbit-squad-1");
    assert_eq!(orbit["seats_added"], 2);
    assert_eq!(orbit["seats"].as_array().unwrap().len(), 2);
    assert_eq!(orbit["seats"][0]["seat"], "orbit-lt");
    assert_eq!(orbit["seats"][0]["rank"], "lieutenant");
    assert_eq!(orbit["seats"][1]["seat"], "orbit-sgt-1");
    assert_eq!(orbit["seats"][1]["rank"], "sergeant");
    assert_eq!(orbit["seats"][1]["reports_to"], "orbit-lt");
    assert_eq!(orbit["grants_authority"], false);
    assert_eq!(orbit["grants_routes"], false);

    // Replay of identical platoon add creates zero additional seats and keeps revision stable.
    let replay = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "platoon",
            "orbit",
            "--provider",
            "codex",
            "--mode",
            "attack",
            "--reason",
            "staff orbit delivery",
            "--group",
            "g-30",
            "--json",
        ],
        b"",
    );
    assert_eq!(replay["outcome"], "replayed");
    assert_eq!(replay["seats_added"], 0);
    assert_eq!(replay["revision"], orbit["revision"]);

    // Colonel adds a defend platoon: starts with LT alone (0 squads, 0 sergeants).
    let scribe = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "platoon",
            "scribe",
            "--provider",
            "codex",
            "--mode",
            "defend",
            "--group",
            "g-30",
            "--json",
        ],
        b"",
    );
    assert_eq!(scribe["outcome"], "created");
    assert_eq!(scribe["mode"], "defend");
    assert_eq!(scribe["commander"], "scribe-lt");
    assert_eq!(scribe["initial_squad"], Value::Null);
    assert_eq!(scribe["seats_added"], 1);
    assert_eq!(scribe["seats"].as_array().unwrap().len(), 1);

    // Duplicate repository across platoons is refused.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "platoon",
            "orbit-copy",
            "--repo",
            "orbit",
            "--provider",
            "codex",
            "--mode",
            "defend",
            "--group",
            "g-30",
            "--json",
        ],
        b"",
        "duplicate_repo",
    );

    // Non-colonel seat and unbound session are refused as structural writers.
    home.join("g-30", "orbit-lt", "sess-orbit-lt");
    home.refused(
        Some("sess-orbit-lt"),
        &[
            "unit",
            "add",
            "platoon",
            "canon",
            "--provider",
            "claude",
            "--mode",
            "defend",
            "--group",
            "g-30",
            "--json",
        ],
        b"",
        "colonel_required",
    );
    home.refused(
        Some("sess-unbound"),
        &[
            "unit",
            "add",
            "platoon",
            "canon",
            "--provider",
            "claude",
            "--mode",
            "defend",
            "--group",
            "g-30",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );

    // Suspended group refuses new unit assignments.
    let current_rev = scribe["revision"].as_u64().unwrap().to_string();
    home.ok(
        Some("sess-colonel"),
        &[
            "group",
            "update",
            "g-30",
            "--revision",
            &current_rev,
            "--suspend",
            "--reason",
            "hold",
            "--json",
        ],
        b"",
    );
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "platoon",
            "canon",
            "--provider",
            "claude",
            "--mode",
            "defend",
            "--group",
            "g-30",
            "--json",
        ],
        b"",
        "group_state",
    );

    home.assert_no_seat_folders();
}

#[test]
fn reinforce_attack_and_defend_replay_and_reject_overlap_provider_and_excess_privates() {
    let home = Home::new();
    home.open_plan("g-31", "att-open-31", PLAN);
    home.join("g-31", "0-colonel", "sess-colonel");

    // Defend platoon `scribe` starts with LT alone and accepts temporary exceptional help.
    let defend_help = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "ci-fix",
            "--parent",
            "scribe",
            "--reason",
            "red base CI exceeds lieutenant capacity",
            "--scope",
            "scripts/ci",
            "--exit-condition",
            "base CI green on agent-main",
            "--request-id",
            "req-scribe-ci-1",
            "--group",
            "g-31",
            "--json",
        ],
        b"",
    );
    assert_eq!(defend_help["outcome"], "created");
    assert_eq!(defend_help["temporary"], true);
    assert_eq!(defend_help["commander"], "scribe-sgt-1");
    assert_eq!(defend_help["seats_added"], 1);
    assert_eq!(defend_help["via"], "0-colonel");

    // Replaying reinforcement returns the existing seat and creates zero additional seats.
    let defend_replay = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "ci-fix",
            "--parent",
            "scribe",
            "--reason",
            "red base CI exceeds lieutenant capacity",
            "--scope",
            "scripts/ci",
            "--exit-condition",
            "base CI green on agent-main",
            "--request-id",
            "req-scribe-ci-1",
            "--group",
            "g-31",
            "--json",
        ],
        b"",
    );
    assert_eq!(defend_replay["outcome"], "replayed");
    assert_eq!(defend_replay["commander"], "scribe-sgt-1");
    assert_eq!(defend_replay["seats_added"], 0);
    assert_eq!(defend_replay["revision"], defend_help["revision"]);

    let scribe_sergeants = home.ok(
        None,
        &[
            "roster", "list", "--rank", "sergeant", "--unit", "scribe", "--group", "g-31", "--json",
        ],
        b"",
    );
    assert_eq!(scribe_sergeants["seats"].as_array().unwrap().len(), 1);

    // Attack platoon `orbit` reinforces with a disjoint squad + two same-family privates.
    let dashboard = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "dashboard",
            "--parent",
            "orbit",
            "--reason",
            "separate UI stream",
            "--scope",
            "crates/ui",
            "--worktree",
            "wt-dashboard",
            "--exit-condition",
            "dashboard PR merged",
            "--private",
            "helper-a",
            "--private",
            "helper-b:codex",
            "--group",
            "g-31",
            "--json",
        ],
        b"",
    );
    assert_eq!(dashboard["outcome"], "created");
    assert_eq!(dashboard["temporary"], false);
    assert_eq!(dashboard["commander"], "orbit-sgt-2");
    assert_eq!(dashboard["seats_added"], 1);
    assert_eq!(dashboard["member_count"], 3);
    assert_eq!(dashboard["privates"].as_array().unwrap().len(), 2);
    assert_eq!(dashboard["privates"][0]["has_seat"], false);
    assert_eq!(dashboard["privates"][0]["reports_to"], "orbit-sgt-2");
    assert_eq!(dashboard["privates"][0]["provider"], "codex");
    assert_eq!(dashboard["privates"][1]["has_seat"], false);

    // Confirm privates added ZERO Formation seats to the roster.
    let roster_all = home.ok(None, &["roster", "list", "--group", "g-31", "--json"], b"");
    let seat_names: Vec<&str> = roster_all["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["seat"].as_str().unwrap())
        .collect();
    assert!(seat_names.contains(&"orbit-sgt-2"));
    assert!(!seat_names.contains(&"helper-a"));
    assert!(!seat_names.contains(&"helper-b"));

    // Overlapping writer scopes (exact, child, parent, wildcard, same worktree) are rejected.
    for (squad_id, scope, worktree) in [
        ("ui-dup", "crates/ui", None),
        ("ui-child", "crates/ui/widgets", None),
        ("ui-parent", "crates", None),
        ("ui-root", ".", None),
        ("ui-wt-dup", "crates/other", Some("wt-dashboard")),
    ] {
        let mut args = vec![
            "unit",
            "add",
            "squad",
            squad_id,
            "--parent",
            "orbit",
            "--reason",
            "overlap test",
            "--scope",
            scope,
            "--exit-condition",
            "done",
            "--group",
            "g-31",
            "--json",
        ];
        if let Some(wt) = worktree {
            args.extend(["--worktree", wt]);
        }
        home.refused(Some("sess-colonel"), &args, b"", "overlapping_scope");
    }

    // Disjoint sibling prefix (`crates/ui2`) is accepted cleanly.
    let ui2 = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "ui-v2",
            "--parent",
            "orbit",
            "--reason",
            "sibling scope",
            "--scope",
            "crates/ui2",
            "--exit-condition",
            "done",
            "--group",
            "g-31",
            "--json",
        ],
        b"",
    );
    assert_eq!(ui2["commander"], "orbit-sgt-3");

    // Wrong provider on squad or private is rejected without mutating roster.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "wrong-prov",
            "--parent",
            "orbit",
            "--provider",
            "claude",
            "--reason",
            "wrong family",
            "--scope",
            "crates/wrong",
            "--exit-condition",
            "done",
            "--group",
            "g-31",
            "--json",
        ],
        b"",
        "mixed_platoon_provider",
    );
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "wrong-priv",
            "--parent",
            "orbit",
            "--reason",
            "wrong private family",
            "--scope",
            "crates/wrong-priv",
            "--exit-condition",
            "done",
            "--private",
            "helper-bad:claude",
            "--group",
            "g-31",
            "--json",
        ],
        b"",
        "mixed_platoon_provider",
    );

    // Excess privates (3 privates -> 4 squad members) are rejected without mutating roster.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "too-many",
            "--parent",
            "orbit",
            "--reason",
            "excess helpers",
            "--scope",
            "crates/excess",
            "--exit-condition",
            "done",
            "--private",
            "p1",
            "--private",
            "p2",
            "--private",
            "p3",
            "--group",
            "g-31",
            "--json",
        ],
        b"",
        "squad_member_limit",
    );

    let after_roster = home.ok(None, &["roster", "list", "--group", "g-31", "--json"], b"");
    assert_eq!(
        after_roster["seats"].as_array().unwrap().len(),
        seat_names.len() + 1,
        "only ui-v2 should have been added after dashboard"
    );
    home.assert_no_seat_folders();
}

#[test]
fn company_superior_consolidation_via_chain_and_company_platoon_limit() {
    let home = Home::new();
    home.open_plan("g-32", "att-open-32", &company_plan());
    home.join("g-32", "0-colonel", "sess-colonel");

    // Platoon `scribe` reports to company `tools` (`tools-capt`): omitting --via refuses.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "fix-1",
            "--parent",
            "scribe",
            "--reason",
            "urgent fix",
            "--scope",
            "src/fix",
            "--exit-condition",
            "fix merged",
            "--group",
            "g-32",
            "--json",
        ],
        b"",
        "superior_required",
    );

    // Bypassing the company captain with --via 0-colonel refuses.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "fix-1",
            "--parent",
            "scribe",
            "--reason",
            "urgent fix",
            "--scope",
            "src/fix",
            "--exit-condition",
            "fix merged",
            "--via",
            "0-colonel",
            "--group",
            "g-32",
            "--json",
        ],
        b"",
        "invalid_superior",
    );

    // Consolidating via current company superior (`tools-capt`) succeeds.
    let fix = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "fix-1",
            "--parent",
            "scribe",
            "--reason",
            "urgent fix",
            "--scope",
            "src/fix",
            "--exit-condition",
            "fix merged",
            "--via",
            "tools-capt",
            "--group",
            "g-32",
            "--json",
        ],
        b"",
    );
    assert_eq!(fix["via"], "tools-capt");
    assert_eq!(fix["commander"], "scribe-sgt-1");

    // Company `tools` holds up to 5 platoons; adding a 6th is refused.
    for extra in ["p3", "p4", "p5"] {
        home.ok(
            Some("sess-colonel"),
            &[
                "unit",
                "add",
                "platoon",
                extra,
                "--parent",
                "tools",
                "--provider",
                "codex",
                "--mode",
                "defend",
                "--group",
                "g-32",
                "--json",
            ],
            b"",
        );
    }
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "platoon",
            "p6",
            "--parent",
            "tools",
            "--provider",
            "codex",
            "--mode",
            "defend",
            "--group",
            "g-32",
            "--json",
        ],
        b"",
        "company_platoon_limit",
    );
}

#[test]
fn confirmed_retirement_pickup_abandonment_last_attack_squad_and_non_reactivation() {
    let home = Home::new();
    home.open_plan("g-33", "att-open-33", PLAN);
    home.join("g-33", "0-colonel", "sess-colonel");
    home.join("g-33", "orbit-lt", "sess-orbit-lt");

    // Reinforce `orbit` (attack) with `dashboard` + 2 privates and `scribe` (defend) with `ci-fix`.
    home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "dashboard",
            "--parent",
            "orbit",
            "--reason",
            "dashboard feature",
            "--scope",
            "crates/ui",
            "--exit-condition",
            "merged",
            "--request-id",
            "req-dash-1",
            "--private",
            "dash-h1",
            "--private",
            "dash-h2",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );
    home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "ci-fix",
            "--parent",
            "scribe",
            "--reason",
            "red CI",
            "--scope",
            "scripts/ci",
            "--exit-condition",
            "CI green",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );

    // Unconfirmed retirement refuses with confirmation_required.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "confirmation_required",
    );

    // Missing pickup fields refuses with pickup_required.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "pickup_required",
    );

    // Abandonment on claims, worktree, evidence, or uncollected active helper results is refused.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "abandoned remaining tasks",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "removed after verify",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "retirement_abandonment",
    );
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "left behind on disk",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "retirement_abandonment",
    );
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "none",
            "--worktree",
            "removed after verify",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "retirement_abandonment",
    );
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "removed after verify",
            "--helper-results",
            "none",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "retirement_abandonment",
    );

    // Bare `pending claims` wording is genuine abandonment and still refuses.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "pending claims",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "removed after verify",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "retirement_abandonment",
    );

    // An unrelated negated statement before a comma must not suppress an affirmative
    // abandonment statement on an otherwise eligible retirement, and state stays unchanged.
    let before_mixed = home.ok(
        None,
        &["unit", "show", "dashboard", "--group", "g-33", "--json"],
        b"",
    );
    assert_eq!(before_mixed["active"], true);
    assert!(before_mixed["retired_at"].is_null());
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "No conflicts, cleanup pending.",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "retirement_abandonment",
    );
    let after_mixed = home.ok(
        None,
        &["unit", "show", "dashboard", "--group", "g-33", "--json"],
        b"",
    );
    assert_eq!(after_mixed, before_mixed);

    // A two-clause `, and` summary is affirmative abandonment, not a negated list.
    for worktree in [
        "No conflicts, and dirty files.",
        "No conflicts, and pending cleanup.",
        "No conflicts, and skipped tests failed.",
    ] {
        home.refused(
            Some("sess-colonel"),
            &[
                "unit",
                "retire",
                "squad",
                "dashboard",
                "--confirm",
                "--claims",
                "all claims closed",
                "--evidence",
                "ci-log-1",
                "--worktree",
                worktree,
                "--helper-results",
                "dash-h1 and dash-h2 merged",
                "--group",
                "g-33",
                "--json",
            ],
            b"",
            "retirement_abandonment",
        );
    }
    let after_and = home.ok(
        None,
        &["unit", "show", "dashboard", "--group", "g-33", "--json"],
        b"",
    );
    assert_eq!(after_and, before_mixed);

    // Open request held by orbit-sgt-2 blocks retirement until settled.
    home.join("g-33", "orbit-sgt-2", "sess-sgt-2");
    let opened_req = home.ok(
        Some("sess-sgt-2"),
        &[
            "request",
            "open",
            "--class",
            "ship",
            "--record",
            "PR-dashboard",
            "--ask",
            "Ship dashboard PR?",
            "--option",
            "a:ship",
            "--option",
            "b:hold",
            "--recommend",
            "a",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );
    let req_id = opened_req["id"].as_str().unwrap().to_owned();
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "removed after verify",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    // Negated pickup wording (`zero abandoned`, `none missing`, `no dirty`) passes the
    // abandonment check, so this attempt reaches the obligations check instead.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "zero abandoned tasks",
            "--evidence",
            "none missing",
            "--worktree",
            "no dirty files; removed after verify",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    // Separately negated comma-separated clauses also pass the abandonment check.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "No conflicts, no pending cleanup.",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    // One negator over a comma-separated list stays negated, so this attempt
    // reaches the obligations check instead of retirement_abandonment.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "No pending cleanup, unresolved claims, or losses.",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    // A negated two-item `, or` alternative stays negated as well.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "ci-log-1",
            "--worktree",
            "No pending cleanup, or lost commits.",
            "--helper-results",
            "dash-h1 and dash-h2 merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "seat_obligations",
    );
    // The negator reaches every item of a three-item list, including a last
    // item that holds an abandonment word.
    for worktree in [
        "No pending cleanup, unresolved claims, or lost commits.",
        "No pending cleanup, unresolved claims, or dirty files.",
        "No conflicts, unresolved claims, and pending work.",
        "No conflicts, clean worktree, or lost commits.",
    ] {
        home.refused(
            Some("sess-colonel"),
            &[
                "unit",
                "retire",
                "squad",
                "dashboard",
                "--confirm",
                "--claims",
                "all claims closed",
                "--evidence",
                "ci-log-1",
                "--worktree",
                worktree,
                "--helper-results",
                "dash-h1 and dash-h2 merged",
                "--group",
                "g-33",
                "--json",
            ],
            b"",
            "seat_obligations",
        );
    }
    // A list outside the negated one, or an affirmative item, still refuses.
    for worktree in [
        "No conflicts, unresolved claims, or cleanup pending.",
        "No conflicts, cleanup pending, or lost commits.",
        "Dirty files, pending cleanup, or lost commits.",
    ] {
        home.refused(
            Some("sess-colonel"),
            &[
                "unit",
                "retire",
                "squad",
                "dashboard",
                "--confirm",
                "--claims",
                "all claims closed",
                "--evidence",
                "ci-log-1",
                "--worktree",
                worktree,
                "--helper-results",
                "dash-h1 and dash-h2 merged",
                "--group",
                "g-33",
                "--json",
            ],
            b"",
            "retirement_abandonment",
        );
    }
    home.ok(
        Some("sess-orbit-lt"),
        &[
            "request", "settle", &req_id, "--option", "a", "--note", "approved", "--group", "g-33",
            "--json",
        ],
        b"",
    );

    // Confirmed retirement accepts one negator over a comma-separated list
    // (`No pending cleanup, unresolved claims, or losses.`) and reconciles privates.
    let retired = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "no pending claims; all handed off to orbit-lt",
            "--evidence",
            "PR-dashboard-ci-green",
            "--worktree",
            "No pending cleanup, unresolved claims, or losses.",
            "--helper-results",
            "dash-h1 and dash-h2 verified and merged",
            "--reason",
            "exit condition met",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["unit"], "dashboard");
    assert_eq!(retired["retired_units"], json!(["dashboard"]));
    assert_eq!(retired["retired_seats"], json!(["orbit-sgt-2"]));
    assert_eq!(
        retired["reconciled_privates"],
        json!(["dash-h1", "dash-h2"])
    );
    assert_eq!(retired["pickup"]["owner"], "orbit-lt");
    assert_eq!(retired["sessions_released"], 1);
    assert_eq!(retired["artifacts_preserved"], true);
    assert_eq!(retired["history_preserved"], true);

    // Repeated request MUST NOT reactivate the retired squad ID or request ID.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "dashboard",
            "--parent",
            "orbit",
            "--reason",
            "dashboard feature",
            "--scope",
            "crates/ui",
            "--exit-condition",
            "merged",
            "--request-id",
            "req-dash-1",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "unit_retired",
    );
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "dashboard-next",
            "--parent",
            "orbit",
            "--reason",
            "reuse seat attempt",
            "--scope",
            "crates/ui",
            "--exit-condition",
            "merged",
            "--seat",
            "orbit-sgt-2",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "seat_retired",
    );

    // A new squad ID under `orbit` gets a fresh seat ID (`orbit-sgt-3`) and can reuse the
    // now-released write scope `crates/ui`.
    let metrics = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "metrics",
            "--parent",
            "orbit",
            "--reason",
            "follow-up UI metrics",
            "--scope",
            "crates/ui",
            "--exit-condition",
            "metrics merged",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );
    assert_eq!(metrics["commander"], "orbit-sgt-3");

    // Retire `metrics` first so `orbit` is back down to its single required attack squad.
    home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "metrics",
            "--confirm",
            "--claims",
            "none remaining",
            "--evidence",
            "metrics-ci-green",
            "--worktree",
            "cleaned after verification",
            "--helper-results",
            "none",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );

    // Removing the last required attack squad (`orbit-squad-1`) is refused.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "orbit-squad-1",
            "--confirm",
            "--claims",
            "none remaining",
            "--evidence",
            "orbit-ci-green",
            "--worktree",
            "cleaned after verification",
            "--helper-results",
            "none",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "last_attack_squad",
    );

    // Retiring defend platoon `scribe` while its temporary squad `ci-fix` is active refuses.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "platoon",
            "scribe",
            "--confirm",
            "--claims",
            "none",
            "--evidence",
            "scribe-handoff",
            "--worktree",
            "none",
            "--helper-results",
            "none",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "active_child_units",
    );

    // Retiring the sole temporary squad `ci-fix` of defend platoon `scribe` succeeds.
    home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "ci-fix",
            "--confirm",
            "--claims",
            "base CI claim closed",
            "--evidence",
            "ci-green-run-9",
            "--worktree",
            "cleaned after verify",
            "--helper-results",
            "none",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );

    // Now retiring defend platoon `scribe` and attack platoon `orbit` both succeed leaf-first.
    let retired_scribe = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "platoon",
            "scribe",
            "--confirm",
            "--claims",
            "drain idle and handed off",
            "--evidence",
            "scribe-final-handoff",
            "--worktree",
            "none",
            "--helper-results",
            "none",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired_scribe["retired_units"], json!(["scribe"]));
    assert_eq!(retired_scribe["retired_seats"], json!(["scribe-lt"]));
    assert_eq!(retired_scribe["pickup"]["owner"], "0-colonel");

    let retired_orbit = home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "platoon",
            "orbit",
            "--confirm",
            "--claims",
            "all claims handed to colonel",
            "--evidence",
            "orbit-final-handoff",
            "--worktree",
            "cleaned after verify",
            "--helper-results",
            "none",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
    );
    assert_eq!(
        retired_orbit["retired_units"],
        json!(["orbit-squad-1", "orbit"])
    );
    assert_eq!(
        retired_orbit["retired_seats"],
        json!(["orbit-sgt-1", "orbit-lt"])
    );
    assert_eq!(retired_orbit["pickup"]["owner"], "0-colonel");

    // Repeated platoon add cannot reactivate retired platoon `scribe`.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "platoon",
            "scribe",
            "--provider",
            "codex",
            "--mode",
            "defend",
            "--group",
            "g-33",
            "--json",
        ],
        b"",
        "unit_retired",
    );

    home.assert_no_seat_folders();
}

#[test]
fn reinforce_and_retire_preserve_artifact_original_author_and_touch_no_seat_folders() {
    let home = Home::new();
    home.open_plan("g-34", "att-open-34", PLAN);
    home.join("g-34", "0-colonel", "sess-colonel");

    // Reinforce `orbit` with `dashboard`, join its sergeant, and verify no directories exist yet.
    home.ok(
        Some("sess-colonel"),
        &[
            "unit",
            "add",
            "squad",
            "dashboard",
            "--parent",
            "orbit",
            "--reason",
            "dashboard verification test",
            "--scope",
            "crates/ui",
            "--exit-condition",
            "verified and merged",
            "--group",
            "g-34",
            "--json",
        ],
        b"",
    );
    home.join("g-34", "orbit-sgt-2", "sess-sgt-2");
    assert!(!home.path().join("groups").exists());
    home.assert_no_seat_folders();

    // Save a durable verification artifact authored by `orbit-sgt-2`.
    let proof_path = home.root.path().join("proof.log");
    std::fs::write(&proof_path, b"make ci passed\n").unwrap();
    let saved = evidence::save(
        &home.path(),
        "g-34",
        "orbit-sgt-2",
        Some("sess-sgt-2"),
        &proof_path,
        None,
    );
    let art_id = saved.as_str().to_owned();

    // Missing artifact ID in --evidence is refused.
    home.refused(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            "art-does-not-exist",
            "--worktree",
            "cleaned",
            "--helper-results",
            "none",
            "--group",
            "g-34",
            "--json",
        ],
        b"",
        "artifact_not_found",
    );

    // Retire `dashboard` citing the ready artifact ID in --evidence.
    let retired_human = home.run_v2_human(
        Some("sess-colonel"),
        &[
            "unit",
            "retire",
            "squad",
            "dashboard",
            "--confirm",
            "--claims",
            "all claims closed",
            "--evidence",
            &art_id,
            "--worktree",
            "cleaned after verify",
            "--helper-results",
            "none",
            "--group",
            "g-34",
        ],
        b"",
    );
    assert!(retired_human.contains("retired       dashboard"));
    assert!(retired_human.contains("original authors preserved"));

    // Verify no seat folders exist and the artifact verifies with original author intact.
    home.assert_no_seat_folders();
    use formation_store::contract::{ArtifactAccess, ArtifactAttribution};
    let verified = formation_store::HomeStore::open(&home.path())
        .unwrap()
        .verify_artifact(
            &formation_store::GroupId::try_new("g-34").unwrap(),
            &saved,
            ArtifactAccess::Operator,
        )
        .unwrap();
    assert_eq!(verified.verified_byte_size, Some(15));
    assert_eq!(
        verified.record.attribution,
        ArtifactAttribution::VerifiedSeat {
            seat_id: "orbit-sgt-2".to_owned(),
            occupant_generation: 1,
            session_id: Some(formation_store::SessionId::try_new("sess-sgt-2").unwrap())
        }
    );

    // `unit show dashboard` and `unit list --deployed` show retired unit metadata read-only.
    let shown = home.ok(
        None,
        &["unit", "show", "dashboard", "--group", "g-34", "--json"],
        b"",
    );
    assert_eq!(shown["id"], "dashboard");
    assert_eq!(shown["kind"], "squad");
    assert_eq!(shown["active"], false);
    assert_eq!(shown["status"], "active");
    assert_eq!(shown["pickup"]["evidence"], json!([art_id]));
    assert!(shown["retired_at"].is_string());

    let shown_human =
        home.run_v2_human(None, &["unit", "show", "dashboard", "--group", "g-34"], b"");
    assert!(
        shown_human.contains("status        retired"),
        "{shown_human}"
    );
    assert!(
        !shown_human.contains("status        active"),
        "{shown_human}"
    );
    assert!(shown_human.contains("kind          squad"));
    assert!(shown_human.contains("pickup owner  orbit-lt"));

    let listed_human = home.run_v2_human(
        None,
        &["unit", "list", "--deployed", "--group", "g-34"],
        b"",
    );
    let dashboard_row = listed_human
        .lines()
        .find(|line| line.contains("dashboard"))
        .unwrap_or_else(|| panic!("dashboard row missing: {listed_human}"));
    assert!(
        dashboard_row.contains("retired"),
        "dashboard row: {dashboard_row}\n{listed_human}"
    );
    assert!(
        !dashboard_row.contains("active"),
        "dashboard row: {dashboard_row}\n{listed_human}"
    );

    let listed_json = home.ok(
        None,
        &["unit", "list", "--deployed", "--group", "g-34", "--json"],
        b"",
    );
    let listed_dashboard = listed_json["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|unit| unit["id"] == "dashboard")
        .unwrap_or_else(|| panic!("dashboard unit missing: {listed_json}"));
    assert_eq!(listed_dashboard["active"], false);
    assert_eq!(listed_dashboard["status"], "active");
    assert!(listed_dashboard["retired_at"].is_string());
}

#[test]
fn human_unit_output_escapes_stored_text() {
    let home = Home::new();
    home.open_plan("g-42", "unit-text", PLAN);
    let scope = "docs/a\u{2028}b\u{202e}";
    let reason = r#"host isn't up at "work\stage""#;
    let added = home.run_v2_human(
        None,
        &[
            "unit",
            "add",
            "squad",
            "docs",
            "--parent",
            "scribe",
            "--scope",
            scope,
            "--reason",
            reason,
            "--exit-condition",
            "merged",
            "--group",
            "g-42",
        ],
        b"",
    );
    assert!(
        added.contains("scope         docs/a\\u{2028}b\\u{202e}\n"),
        "{added}"
    );
    let show = ["unit", "show", "docs", "--group", "g-42"];
    let shown = home.run_v2_human(None, &show, b"");
    assert!(
        shown.contains("scope         docs/a\\u{2028}b\\u{202e}\n"),
        "{shown}"
    );
    assert!(
        shown.contains(&format!("reason        {reason}\n")),
        "{shown}"
    );
    assert!(!shown.contains(['\u{2028}', '\u{202e}']), "{shown:?}");
    let stored = home.ok(None, &[&show[..], &["--json"]].concat(), b"");
    assert_eq!(stored["scopes"], json!([scope]));
    assert_eq!(stored["reason"], reason);

    let update = [
        "unit", "update", "scribe", "--mode", "attack", "--group", "g-42",
    ];
    let request = home.ok(None, &[&update[..], &["--json"]].concat(), b"");
    let revision = request["revision"].to_string();
    let watch = "ready\u{2029}\u{9b}\u{2066}";
    let receipt = json!({
        "attention_owner": "resident",
        "attention_watch": watch,
        "ci_watch": "ready",
        "receiver": "scribe-sgt-1",
        "admission_fence": "fence",
        "drain_idle": true,
        "tasks": [],
    });
    let shown = home.run_v2_human(
        None,
        &[&update[..], &["--receipt", &revision]].concat(),
        &serde_json::to_vec(&receipt).unwrap(),
    );
    assert!(shown.contains(r"ready\u2029\u009b\u2066"), "{shown}");
    let state: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(state["inventory"]["attention_watch"], watch);

    home.ok(
        None,
        &[
            "unit",
            "add",
            "squad",
            "extra",
            "--parent",
            "orbit",
            "--scope",
            "crates/extra",
            "--reason",
            "backlog",
            "--exit-condition",
            "merged",
            "--group",
            "g-42",
            "--json",
        ],
        b"",
    );
    let retired = home.run_v2_human(
        None,
        &[
            "unit",
            "retire",
            "squad",
            "extra",
            "--confirm",
            "--claims",
            "closed\u{2028}today",
            "--evidence",
            "review\u{202e} log",
            "--evidence",
            "second\u{2029}log",
            "--worktree",
            "cleaned\u{2066}",
            "--helper-results",
            "none",
            "--reason",
            "work\u{200f} merged",
            "--group",
            "g-42",
        ],
        b"",
    );
    for line in [
        r"claims        closed\u{2028}today",
        r"evidence      review\u{202e} log, second\u{2029}log",
        r"worktree      cleaned\u{2066}",
        r"reason        work\u{200f} merged",
    ] {
        assert!(
            retired.lines().any(|shown| shown == line),
            "{line}: {retired}"
        );
    }
    let show = ["unit", "show", "extra", "--group", "g-42"];
    let shown = home.run_v2_human(None, &show, b"");
    assert!(
        shown.contains("evidence      review\\u{202e} log, second\\u{2029}log\n"),
        "{shown}"
    );
    assert!(!shown.contains(['\u{202e}', '\u{2029}']), "{shown:?}");
    let stored = home.ok(None, &[&show[..], &["--json"]].concat(), b"");
    assert_eq!(
        stored["pickup"]["evidence"],
        json!(["review\u{202e} log", "second\u{2029}log"])
    );
}

#[test]
fn mode_handoffs_resume_at_the_recorded_inventory_and_require_the_receiver() {
    let home = Home::new();
    home.open_plan("g-41", "mode-switch", PLAN);
    home.ok(
        None,
        &[
            "unit",
            "add",
            "squad",
            "docs",
            "--parent",
            "scribe",
            "--scope",
            "docs",
            "--reason",
            "backlog",
            "--exit-condition",
            "merged",
            "--group",
            "g-41",
            "--json",
        ],
        b"",
    );
    home.join("g-41", "scribe-lt", "lt-session");
    home.join("g-41", "scribe-sgt-1", "sgt-session");
    for (mode, old, receiver, session) in [
        ("attack", "defend", "scribe-sgt-1", "sgt-session"),
        ("defend", "attack", "scribe-lt", "lt-session"),
    ] {
        let args = [
            "unit", "update", "scribe", "--mode", mode, "--group", "g-41", "--json",
        ];
        let request = home.ok(None, &args, b"");
        assert_eq!(request["effective"], old);
        let text = "evidence Bearer abcdefghijklmnopqrstuvwx";
        let mut receipt = json!({
            "attention_owner":"resident",
            "attention_watch":text,
            "ci_watch":text,
            "helper_results":{"private-1":text},
            "receiver":receiver,
            "admission_fence":format!("fence-{mode}"),
            "drain_idle":true,
            "tasks":[{
                "id":"example-task",
                "owner":if mode=="attack"{"worker"}else{"scribe-sgt-1"},
                "running":true,
                "worktree":"docs",
                "holds":["operator"],
                "candidate":{
                    "branch":"fix","head":"abc","checks":text,"next_action":text
                }
            }]
        });
        let submit = |state: &Value, input: &Value| {
            let revision = state["revision"].to_string();
            let mut cmd = args.to_vec();
            cmd.extend(["--receipt", &revision]);
            home.ok(None, &cmd, &serde_json::to_vec(input).unwrap())
        };
        let mut invalid = receipt.clone();
        invalid["tasks"][0]["owner"] = json!("invalid owner");
        let mut entry = args.to_vec();
        let expected_revision = request["revision"].to_string();
        entry.extend(["--receipt", &expected_revision]);
        home.refused(
            None,
            &entry,
            &serde_json::to_vec(&invalid).unwrap(),
            "mode_handoff",
        );
        let mut command = home.command(None);
        command
            .env("FIXTURE_TOKEN", "pending handoff evidence")
            .args(&entry);
        let result = support::output_with_input(
            &mut command,
            home.root.path(),
            &serde_json::to_vec(&receipt).unwrap(),
        );
        assert!(result.status.success(), "{result:?}");
        let blocked: Value = serde_json::from_slice(&result.stdout).unwrap();
        let stored = home.ok(None, &args, b"");
        assert!(
            stored["blockers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|message| message.as_str().unwrap().ends_with("[REDACTED]"))
        );
        assert_eq!(
            stored["inventory"]["tasks"][0]["owner"],
            receipt["tasks"][0]["owner"]
        );

        assert_eq!(blocked["effective"], old);
        assert_eq!(blocked["release_holds"], json!([]));
        assert!(blocked["blockers"].as_array().unwrap().len() >= 2);
        assert_eq!(stored, blocked);
        let revision = blocked["revision"].to_string();
        let mut accept = args.to_vec();
        accept.extend(["--accept", &revision]);
        home.refused(Some(session), &accept, b"", "mode_handoff");
        receipt["attention_owner"] = json!("scribe-lt");
        receipt["drain_idle"] = json!(false);
        receipt["tasks"][0]["running"] = json!(false);
        receipt["tasks"][0]["handoff"] = json!(text);
        receipt["tasks"][0]["holds"] = json!(["operator", "reserved"]);
        receipt["tasks"][0]["reservation"] = json!("reserved");
        let mut retry = args.to_vec();
        retry.extend(["--receipt", &revision]);
        let mut replacement = receipt.clone();
        replacement["tasks"][0]["candidate"]["head"] = json!("changed");
        home.refused(
            None,
            &retry,
            &serde_json::to_vec(&replacement).unwrap(),
            "mode_handoff",
        );
        assert_eq!(stored, blocked);
        let ready = submit(&blocked, &receipt);
        assert_eq!(ready["effective"], old);
        assert_eq!(ready["blockers"], json!([]));
        home.refused(Some(session), &accept, b"", "mode_handoff");
        let rev = ready["revision"].to_string();
        let mut current = args.to_vec();
        current.extend(["--accept", &rev]);
        home.refused(None, &current, b"", "mode_handoff");
        let done = home.ok(Some(session), &current, b"");
        assert_eq!(done["effective"], mode);
        assert_eq!(done["accepted_by"], receiver);
        assert_eq!(done["release_holds"], json!([format!("fence-{mode}")]));
        // STD-05 R13 writer inventory: all free-text paths in a mode checkpoint.
        let inventory = &done["inventory"];
        for path in [
            "/attention_watch",
            "/ci_watch",
            "/helper_results/private-1",
            "/tasks/0/handoff",
            "/tasks/0/candidate/checks",
            "/tasks/0/candidate/next_action",
        ] {
            assert_eq!(
                inventory.pointer(path).unwrap(),
                "evidence Bearer [REDACTED]",
                "{path}"
            );
        }
        assert_eq!(inventory["tasks"][0]["candidate"]["branch"], "fix");
        assert_eq!(inventory["tasks"][0]["candidate"]["head"], "abc");
        assert_eq!(inventory["tasks"][0]["holds"], receipt["tasks"][0]["holds"]);
        assert_eq!(home.ok(None, &args, b""), done);
    }
}

#[test]
fn company_cutover_preserves_the_request_and_retries_offline_pickup() {
    let home = Home::new();
    home.open_plan("g-81", "company-cutover", PLAN);
    let colonel = Some("session-hq");
    home.join("g-81", "0-colonel", "session-hq");
    let create = [
        "unit",
        "add",
        "company",
        "tools",
        "--platoon",
        "scribe",
        "--revision",
        "1",
        "--generation",
        "1",
        "--reason",
        "coordinate shared releases Bearer abcdefghijklmnopqrstuvwx",
        "--group",
        "g-81",
        "--json",
        "--authorize-expansion",
    ];
    home.refused(colonel, &create, b"", "receiver_required");
    home.join("g-81", "tools-capt", "session-tools");
    home.refused(
        colonel,
        &create[..create.len() - 1],
        b"",
        "expansion_required",
    );
    let result = home.ok(colonel, &create, b"");
    let company = home.ok(
        colonel,
        &["unit", "show", "tools", "--group", "g-81", "--json"],
        b"",
    );
    assert_eq!(
        company["reason"],
        "coordinate shared releases Bearer [REDACTED]"
    );
    assert_eq!(result["revision"], 2);
    assert_eq!(result["pending"], json!(["scribe-lt"]));
    home.refused(colonel, &create, b"", "stale_revision");
    home.join("g-81", "scribe-lt", "session-scribe");
    for _ in 0..2 {
        let retry = home.ok(
            colonel,
            &[
                "unit",
                "move",
                "--retry",
                "--revision",
                "2",
                "--group",
                "g-81",
                "--json",
            ],
            b"",
        );
        assert_eq!(retry["pending"], json!([]));
    }
    let opened = home.ok(
        Some("session-scribe"),
        &[
            "request",
            "open",
            "--class",
            "ship",
            "--record",
            "PR-81",
            "--ask",
            "Ship release?",
            "--option",
            "a:ship",
            "--option",
            "b:hold",
            "--recommend",
            "a",
            "--group",
            "g-81",
            "--json",
        ],
        b"",
    );
    assert_eq!(opened["holder"], "tools-capt");
    let request = opened["id"].as_str().unwrap();
    let movement = [
        "unit",
        "move",
        "scribe",
        "--parent",
        "hq",
        "--revision",
        "2",
        "--reason",
        "release complete",
        "--group",
        "g-81",
        "--json",
    ];
    home.refused(Some("session-tools"), &movement, b"", "colonel_required");
    let moved = home.ok(colonel, &movement, b"");
    assert_eq!(moved["revision"], 3);
    let current = home.ok(
        Some("session-scribe"),
        &["request", "show", request, "--group", "g-81", "--json"],
        b"",
    );
    assert_eq!(current["holder"], "0-colonel");
    assert_eq!(current["id"], request);
    home.refused(
        Some("session-tools"),
        &movement,
        b"",
        "unauthorized_session",
    );
}

#[test]
fn company_capacity_and_confirmed_dissolution() {
    let home = Home::new();
    let mut plan: Value = serde_json::from_slice(&minimal_battalion_plan()).unwrap();
    for index in 1..=6 {
        let name = format!("repo{index}");
        plan["units"].as_array_mut().unwrap().push(json!({
            "id":name, "repo":name, "parent":"hq",
            "kind":"platoon", "provider":"codex", "mode":"defend"
        }));
    }
    home.open_plan("g-82", "six-quiet", &serde_json::to_vec(&plan).unwrap());
    home.join("g-82", "0-colonel", "session-hq");
    home.join("g-82", "tools-capt", "session-tools");
    let colonel = Some("session-hq");
    for index in 1..=6 {
        let mut args = if index == 1 {
            vec!["unit", "add", "company", "tools", "--platoon", "repo1"]
        } else {
            vec!["unit", "move", "repo", "--parent", "tools"]
        };
        let name = format!("repo{index}");
        if index > 1 {
            args[2] = &name;
        }
        let revision = index.to_string();
        args.extend([
            "--revision",
            &revision,
            "--generation",
            "1",
            "--authorize-expansion",
            "--reason",
            "shared releases",
            "--group",
            "g-82",
            "--json",
        ]);
        if index == 6 {
            home.refused(colonel, &args, b"", "company_platoon_limit");
        } else {
            home.ok(colonel, &args, b"");
        }
    }
    let result = home.ok(
        colonel,
        &[
            "unit",
            "retire",
            "company",
            "tools",
            "--revision",
            "6",
            "--confirm",
            "--reason",
            "members independent",
            "--group",
            "g-82",
            "--json",
        ],
        b"",
    );
    assert_eq!(result["revision"], 7);
}

#[test]
fn home_group_targets_resolve_or_refuse_in_each_command_familys_words() {
    // (command, path refusal)
    let families: [(&[&str], &str); 3] = [
        (
            &["duty", "list", "--assigned"],
            "artifact commands require a group ID in formation.sqlite3, not a directory path",
        ),
        (
            &["roster", "update", "orbit-lt", "--title", "scheduler"],
            "roster commands require a group ID in formation.sqlite3, not a directory path",
        ),
        (
            &["unit", "retire", "squad", "absent"],
            "unit commands require a group ID in formation.sqlite3, not a directory path",
        ),
    ];
    let home = Home::new();
    let refusal = |stderr: &[u8]| serde_json::from_slice::<Value>(stderr).unwrap();
    let on_terminal = |args: &[&str]| {
        let mut command = home.command(None);
        command.args(args).arg("--json");
        support::on_terminal(command)
    };
    let none_active =
        json!({"code": "room_required", "error": "group required: no group is active"});
    for (args, ..) in families {
        let out = on_terminal(args);
        assert_eq!(refusal(out.stderr.as_bytes()), none_active, "{args:?}");
    }

    home.open_plan("g-23", "open-first", PLAN);
    let _ = legacy_room::seed_sql(&home.path().join("rooms/old"), "");
    for (args, path) in families {
        for (target, code, message) in [
            ("./g-23", "invalid_group_id", path),
            (
                "old",
                "legacy_read_only",
                "`old` is a legacy group and read-only",
            ),
            ("absent", "group_not_found", "group `absent` not found"),
        ] {
            let out = home.run(None, &[args, &["--group", target, "--json"]].concat(), b"");
            assert_eq!(out.status.code(), Some(1), "{args:?} {target}: {out:?}");
            assert_eq!(
                refusal(&out.stderr),
                json!({"code": code, "error": message}),
                "{args:?} {target}"
            );
        }
    }
    // One active group is the terminal default, so each family gets past resolution.
    for (args, ..) in &families[..2] {
        let out = on_terminal(args);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
    }
    let out = on_terminal(families[2].0);
    assert_eq!(
        refusal(out.stderr.as_bytes())["error"],
        "unit `absent` does not exist in group `g-23`"
    );

    home.open_plan("g-24", "open-second", PLAN);
    let multiple = json!({
        "code": "room_required",
        "error": "group required: multiple groups are not closed: g-23, g-24; pass --group <id>",
    });
    for (args, ..) in families {
        let out = on_terminal(args);
        assert_eq!(refusal(out.stderr.as_bytes()), multiple, "{args:?}");
    }
}

#[test]
fn seat_and_unit_changes_record_who_made_them() {
    let home = Home::new();
    home.open_plan("g-83", "audit", &company_plan());
    home.join("g-83", "0-colonel", "session-hq");
    home.join("g-83", "tools-capt", "session-tools");
    let run = |session: Option<&str>, args: &str| {
        let mut args: Vec<&str> = args.split('|').collect();
        args.extend(["--group", "g-83", "--json"]);
        let mut command = home.command(session);
        command.env("USER", "auditor").args(&args);
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{args:?}: {out:?}");
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        result
    };
    let mut expected = Vec::new();
    for (session, caller, seat, unit, planned) in [
        (None, "general", "0-maj-one", "one", "scribe"),
        (Some("session-hq"), "0-colonel", "0-maj-two", "two", "canon"),
    ] {
        for (args, command, target, inputs) in [
            (
                format!("{seat}|--rank|major|--reports-to|0-colonel|--brief-line|task: audit"),
                "roster add",
                seat,
                json!({"rank": "redacted", "set": {"labels": ["task"]}}),
            ),
            (
                format!("{seat}|--brief-line|order: next|--brief-line|task:"),
                "roster update",
                seat,
                json!({"set": {"labels": ["order"]}, "removed": {"labels": ["task"]}}),
            ),
            (
                format!("{seat}|--confirm"),
                "roster retire",
                seat,
                json!({"confirm": {"flag": true}}),
            ),
            (
                format!("platoon|{unit}|--provider|codex|--mode|defend"),
                "unit add",
                unit,
                json!({"kind": "redacted"}),
            ),
            (
                format!(
                    "platoon|{unit}|--confirm|--claims|none left|--evidence|PR 1 green\
                     |--worktree|removed|--helper-results|none"
                ),
                "unit retire",
                unit,
                json!({"kind": "redacted", "confirm": {"flag": true}}),
            ),
            (
                format!("{planned}|--mode|attack"),
                "unit update",
                planned,
                json!({}),
            ),
        ] {
            let _ = run(session, &format!("{}|{args}", command.replace(' ', "|")));
            expected.push((command, caller, session.is_none(), target, inputs));
        }
    }

    // Only the colonel's session can move a platoon into a company.
    let colonel = Some("session-hq");
    let added = run(
        colonel,
        "unit|add|platoon|docs|--provider|codex|--mode|defend",
    );
    expected.push((
        "unit add",
        "0-colonel",
        false,
        "docs",
        json!({"kind": "redacted"}),
    ));
    let revision = &added["revision"];
    let _ = run(
        colonel,
        &format!(
            "unit|move|docs|--parent|tools|--revision|{revision}|--generation|1\
             |--authorize-expansion|--reason|shared releases"
        ),
    );
    expected.push((
        "unit move",
        "0-colonel",
        false,
        "tools",
        json!({"reason": "redacted"}),
    ));

    let events = home.structural_audit();
    assert_eq!(events.len(), expected.len());
    for (event, (command, caller, terminal, target, inputs)) in events.iter().zip(expected) {
        assert_eq!(event["command"], command, "{event}");
        assert_eq!(event["actor"], "auditor", "{event}");
        assert_eq!(event["caller"], caller, "{event}");
        assert!(event["at"].is_string(), "{event}");
        // The stored event leaves out a false `terminal`.
        assert_eq!(
            event["terminal"].as_bool().unwrap_or(false),
            terminal,
            "{event}"
        );
        assert_eq!(event["target"], target, "{event}");
        assert_eq!(event["inputs"], inputs, "{event}");
        assert_eq!(event["status"], "success", "{event}");
        assert!(event["error_code"].is_null(), "{event}");
        assert!(event["duration_ms"].is_u64(), "{event}");
    }
}

/// A replayed `unit add` words the instruction for a commander with no start row from that seat's
/// rank and provider. Commands give a commander a lieutenant or sergeant rank and a provider, so
/// the other two values are written to the store.
#[test]
fn replayed_unit_add_words_a_missing_start_from_the_seat_rank_and_provider() {
    let home = Home::new();
    home.open_plan("g-35", "att-open-35", PLAN);

    let platoon = [
        "unit",
        "add",
        "platoon",
        "dashboard",
        "--provider",
        "codex",
        "--mode",
        "defend",
        "--group",
        "g-35",
        "--json",
    ];
    home.ok(None, &platoon, b"");
    home.seed(
        "UPDATE group_roster_seat SET role = 'colonel' WHERE name = 'dashboard-lt';
         DELETE FROM group_seat_start WHERE seat = 'dashboard-lt';",
    );
    let replay = home.ok(None, &platoon, b"");
    assert_eq!(replay["outcome"], "replayed");
    assert_eq!(
        replay["seats"][0]["action"],
        "join from the opening chat: formation mail join dashboard-lt --group g-35"
    );

    let squad = [
        "unit",
        "add",
        "squad",
        "ci-fix",
        "--parent",
        "scribe",
        "--reason",
        "red base CI",
        "--scope",
        "scripts/ci",
        "--exit-condition",
        "base CI green",
        "--group",
        "g-35",
        "--json",
    ];
    home.ok(None, &squad, b"");
    home.seed(
        "UPDATE group_unit SET provider = '' WHERE unit_id IN ('scribe', 'ci-fix');
         DELETE FROM group_seat_start WHERE seat = 'scribe-sgt-1';",
    );
    let replay = home.ok(None, &squad, b"");
    assert_eq!(replay["outcome"], "replayed");
    assert_eq!(
        replay["seats"][0]["action"],
        "join in an agent session: formation mail join scribe-sgt-1 --group g-35"
    );
}

#[test]
fn unit_show_calls_a_joined_seat_without_activity_never_seen() {
    let home = Home::new();
    home.open_plan("g-84", "att-open-84", &minimal_battalion_plan());

    let member = |shown: &Value| shown["members"][0].clone();
    let human =
        |home: &Home| home.run_v2_human(None, &["unit", "show", "hq", "--group", "g-84"], b"");
    let shown_json = |home: &Home| {
        home.ok(
            None,
            &["unit", "show", "hq", "--group", "g-84", "--json"],
            b"",
        )
    };

    // Never joined: `not joined`, with no generation recorded.
    let before = human(&home);
    assert!(before.contains("(colonel, not joined)"), "{before}");
    assert_eq!(member(&shown_json(&home))["generation"], Value::Null);

    // Freshly joined, no activity yet: `never seen`, as `group show` prints,
    // even though the member carries no `seen` timestamp.
    home.join("g-84", "0-colonel", "sess-colonel-1");
    let fresh = human(&home);
    assert!(fresh.contains("(colonel, never seen)"), "{fresh}");
    assert!(!fresh.contains("(colonel, not joined)"), "{fresh}");
    let fresh_member = member(&shown_json(&home));
    assert_eq!(fresh_member["generation"], 1);
    assert_eq!(fresh_member["seen"], Value::Null);
    let group = home.run_v2_human(None, &["group", "show", "--group", "g-84"], b"");
    assert!(group.contains("never seen"), "{group}");

    // Record activity, then rebind to a new session: the rebind resets
    // `seen`, so the bound seat is again `never seen`, never `not joined`.
    home.ok(
        Some("sess-colonel-1"),
        &["mail", "who", "--group", "g-84", "--json"],
        b"",
    );
    assert!(member(&shown_json(&home))["seen"].is_string());
    home.join("g-84", "0-colonel", "sess-colonel-2");
    let rebound = human(&home);
    assert!(rebound.contains("(colonel, never seen)"), "{rebound}");
    assert!(!rebound.contains("(colonel, not joined)"), "{rebound}");
    let rebound_member = member(&shown_json(&home));
    assert_eq!(rebound_member["generation"], 2);
    assert_eq!(rebound_member["seen"], Value::Null);
}

// One gate answers both unit kinds; the codes, texts and their order are the surface.
#[test]
fn unit_add_replay_and_conflict_gate_words_each_answer_for_both_kinds() {
    let home = Home::new();
    home.open_plan("g-36", "att-open-36", PLAN);
    home.join("g-36", "0-colonel", "sess-colonel");

    let platoon = "unit add platoon alpha --provider codex --mode defend --group g-36 --json";
    let squad = "unit add squad beta --parent scribe --reason r --scope beta --exit-condition done \
                 --group g-36 --json";
    let platoon_keyed = format!("{platoon} --request-id req-alpha");
    let squad_keyed = format!("{squad} --private helper-x --request-id req-beta");
    let run = |command: &str| {
        let args: Vec<&str> = command.split_whitespace().collect();
        home.run(Some("sess-colonel"), &args, b"")
    };
    let check = |rows: &[GateRow]| {
        for (command, expected) in rows {
            let out = run(command);
            match expected {
                Ok(outcome) => {
                    assert!(out.status.success(), "{command}: {out:?}");
                    let added: Value = serde_json::from_slice(&out.stdout).unwrap();
                    assert_eq!(added["outcome"], *outcome, "{command}");
                }
                Err((code, message)) => {
                    assert!(!out.status.success(), "{command}: {out:?}");
                    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
                    assert_eq!(error["code"], *code, "{command}: {error}");
                    assert_eq!(error["error"], *message, "{command}: {error}");
                }
            }
        }
    };

    let bound_platoon =
        "request `req-alpha` is already bound to unit `alpha` with a different assignment";
    let bound_squad =
        "request `req-beta` is already bound to unit `beta` with a different assignment";
    let private_id = "identifier `helper-x` is already used by a private helper";
    let advisor_id = "identifier `architecture` is already used by an advisor";
    check(&[
        (platoon_keyed.clone(), Ok("created")),
        (squad_keyed.clone(), Ok("created")),
        (platoon_keyed.clone(), Ok("replayed")),
        (
            format!("{platoon_keyed} --reason changed"),
            Err(("unit_conflict", bound_platoon)),
        ),
        (
            platoon_keyed.replace("alpha --provider", "other --provider"),
            Err(("unit_conflict", bound_platoon)),
        ),
        (
            platoon.to_owned(),
            Err((
                "unit_conflict",
                "unit `alpha` already exists in group `g-36` with a different assignment",
            )),
        ),
        (
            format!("{squad} --request-id req-beta"),
            Err(("unit_conflict", bound_squad)),
        ),
        (
            format!("{squad} --private helper-x"),
            Err((
                "unit_conflict",
                "unit `beta` already exists in group `g-36` with a different assignment",
            )),
        ),
        (
            platoon.replace("alpha", "helper-x"),
            Err(("duplicate_id", private_id)),
        ),
        (
            squad.replace("squad beta", "squad helper-x"),
            Err(("duplicate_id", private_id)),
        ),
        (
            platoon.replace("alpha", "architecture"),
            Err(("duplicate_id", advisor_id)),
        ),
        (
            squad.replace("squad beta", "squad architecture"),
            Err(("duplicate_id", advisor_id)),
        ),
    ]);

    for unit in ["squad beta", "platoon alpha"] {
        let retire = format!(
            "unit retire {unit} --confirm --claims none --evidence log-1 --worktree none \
             --helper-results merged --group g-36 --json"
        );
        let out = run(&retire);
        assert!(out.status.success(), "{retire}: {out:?}");
    }

    // Retirement answers before the assignment is compared.
    check(&[
        (
            format!("{platoon_keyed} --reason changed"),
            Err((
                "unit_retired",
                "request `req-alpha` belongs to retired unit `alpha` and cannot reactivate it",
            )),
        ),
        (
            platoon.to_owned(),
            Err((
                "unit_retired",
                "unit `alpha` is retired in group `g-36` and cannot be reactivated",
            )),
        ),
        (
            squad.to_owned(),
            Err((
                "unit_retired",
                "unit `beta` is retired in group `g-36` and cannot be reactivated",
            )),
        ),
    ]);
}
