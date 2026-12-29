//! End-to-end matrix against archived and active legacy rooms, `duty.toml`, backups, session
//! routing and artifact-only group layout.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    reason = "failed integration fixtures should panic"
)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[path = "support/evidence.rs"]
mod evidence;
#[allow(dead_code, reason = "shared test support helpers")]
mod support;

use cw_testkit::TempRoot;
use formation_store::GroupId;
use formation_store::HomeStore;
use formation_store::SessionId;
use formation_store::contract::ArtifactAuthorRequest;
use formation_store::contract::ArtifactOperationId;
use formation_store::contract::ArtifactSource;
use formation_store::contract::ArtifactVisibility;
use formation_store::contract::CloseGroup;
use formation_store::contract::GroupCloseKind;
use formation_store::contract::SaveArtifact;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Output;

const BIN: &str = env!("CARGO_BIN_EXE_formation");

const PLAN: &[u8] = include_bytes!("../../../examples/plan.json");

const DUTY: &[u8] = include_bytes!("../../../examples/duty.toml");

struct Home {
    root: TempRoot,
}

impl Home {
    fn new() -> Self {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home().join(".formation");
        private_dir(&home);
        private_dir(&home.join("rooms"));
        Self { root }
    }

    fn path(&self) -> PathBuf {
        self.root.home().join(".formation")
    }

    fn write_duty(&self, bytes: &[u8]) {
        private_file(&self.path().join("duty.toml"), bytes);
    }

    fn run(
        &self,
        session: Option<&str>,
        args: &[&str],
        env: &[(&str, &str)],
        input: &[u8],
    ) -> Output {
        let mut command = self.root.command(BIN);
        if let Some(session) = session {
            command.env("CLAUDE_CODE_SESSION_ID", session);
        }
        for (key, value) in env {
            command.env(key, value);
        }
        command.args(args);
        support::output_with_input(&mut command, self.root.path(), input)
    }

    fn ok_json(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Value {
        let out = self.run(session, args, &[], input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn ok_terminal_json(&self, args: &[&str], input: &[u8]) -> Value {
        let mut command = self.root.command(BIN);
        command.args(args);
        let out = support::on_terminal_with_input(command, self.root.path(), input);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?}: {}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    }

    fn refused(&self, session: Option<&str>, args: &[&str], input: &[u8], code: &str) {
        let out = self.run(session, args, &[], input);
        assert!(
            !out.status.success(),
            "{args:?} unexpectedly succeeded: {out:?}"
        );
        let body: Value = serde_json::from_slice(&out.stderr).unwrap_or_else(|_| {
            panic!(
                "{args:?}: non-JSON stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
        assert_eq!(body["code"], code, "{args:?}: {body}");
    }

    fn sql(&self, db: &Path, script: &str) {
        let mut command = self.root.command("python3");
        command.args([
            "-c",
            "import sqlite3, sys\n\
             conn = sqlite3.connect(sys.argv[1])\n\
             conn.executescript(sys.argv[2])\n\
             conn.close()",
            db.to_str().unwrap(),
            script,
        ]);
        let out = support::output_with_input(&mut command, self.root.path(), b"");
        assert!(out.status.success(), "{script}: {out:?}");
    }
}

fn private_dir(path: &Path) {
    fs::create_dir_all(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn private_file(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn entries(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A join and a rebind create no group, seat or session folder; the first artifact creates only
/// `groups/<id>/artifacts/`.
#[test]
fn join_output_and_artifact_only_layout() {
    let home = Home::new();
    home.write_duty(DUTY);

    // `mail join` refuses an unknown group and never opens one (#897), so open `g-layout` first.
    home.ok_json(
        None,
        &[
            "group",
            "add",
            "--attempt",
            "layout-open",
            "--scribe-id",
            "g-layout",
            "--json",
        ],
        PLAN,
    );

    let v2_first = home.ok_json(
        Some("v2-join-sess-1"),
        &["mail", "join", "orbit-lt", "--group", "g-layout", "--json"],
        b"",
    );
    assert!(v2_first.get("seat_dir").is_none(), "{v2_first}");
    assert_eq!(v2_first["generation"], 1);
    assert_eq!(v2_first["rebound"], false);

    // Rebind the same seat to a new session: still no `seat_dir`, no group/seat/session folder.
    let v2_rebind = home.ok_json(
        Some("v2-join-sess-2"),
        &["mail", "join", "orbit-lt", "--group", "g-layout", "--json"],
        b"",
    );
    assert!(v2_rebind.get("seat_dir").is_none(), "{v2_rebind}");
    assert_eq!(v2_rebind["rebound"], true);

    let v2_human = home.run(
        Some("v2-join-sess-2"),
        &["mail", "join", "orbit-lt", "--group", "g-layout"],
        &[("FORMATION_FORMAT", "human")],
        b"",
    );
    assert!(v2_human.status.success(), "{v2_human:?}");
    let v2_text = String::from_utf8(v2_human.stdout).unwrap();
    assert!(!v2_text.contains("Seat folder:"), "{v2_text}");
    assert!(!home.path().join("groups").exists());
    assert!(!home.path().join("seats").exists());
    assert!(!home.path().join("sessions/v2-join-sess-1").exists());
    assert!(!home.path().join("sessions/v2-join-sess-2").exists());

    let proof = home.root.path().join("layout-proof.log");
    fs::write(&proof, b"first durable artifact\n").unwrap();
    let v2_session = SessionId::try_new("v2-join-sess-2").unwrap();
    HomeStore::open(&home.path())
        .unwrap()
        .save_artifact(&SaveArtifact {
            group_id: &GroupId::try_new("g-layout").unwrap(),
            operation_id: &ArtifactOperationId::try_new("layout-proof").unwrap(),
            source: ArtifactSource::File {
                path: &proof,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-lt",
                occupant_generation: 2,
                session_id: Some(&v2_session),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: None,
            at: 1,
        })
        .unwrap();
    assert_eq!(entries(&home.path().join("groups/g-layout")), ["artifacts"]);
}

/// A full-home backup restores its artifacts, and an unsupported future schema version is refused.
#[test]
fn a_home_backup_restores_artifacts_and_a_future_schema_is_refused() {
    let home = Home::new();
    home.write_duty(DUTY);
    // Full-home backup/restore round-trip keeps a durable artifact.
    home.ok_json(
        None,
        &[
            "group",
            "add",
            "--attempt",
            "backup-open",
            "--scribe-id",
            "g-backup",
            "--json",
        ],
        PLAN,
    );
    home.ok_json(
        Some("backup-orbit-sess"),
        &["mail", "join", "orbit-lt", "--group", "g-backup", "--json"],
        b"",
    );
    let proof = home.root.path().join("backup-proof.log");
    fs::write(&proof, b"round-trip artifact payload\n").unwrap();
    let art_id = evidence::save(
        &home.path(),
        "g-backup",
        "orbit-lt",
        Some("backup-orbit-sess"),
        &proof,
        None,
    );

    let backup_dir = home.root.path().join("home-backup");
    let restored_dir = home.root.path().join("home-restored");
    let store = HomeStore::open(&home.path()).unwrap();
    store.backup_home(&backup_dir, 40).unwrap();
    HomeStore::restore_home(&backup_dir, &restored_dir).unwrap();
    let restored_store = HomeStore::open(&restored_dir).unwrap();
    let restored_art = restored_store
        .verify_artifact(
            &GroupId::try_new("g-backup").unwrap(),
            &art_id,
            formation_store::contract::ArtifactAccess::Operator,
        )
        .unwrap();
    assert_eq!(
        restored_art.verified_byte_size,
        Some(b"round-trip artifact payload\n".len() as u64)
    );
    let restored_file = restored_dir
        .join("groups/g-backup/artifacts")
        .join(art_id.as_str())
        .join(&restored_art.record.original_name);
    assert_eq!(
        fs::read(&restored_file).unwrap(),
        b"round-trip artifact payload\n"
    );
    // Bumping SQLite user_version to an unsupported future schema fails closed without fallback.
    home.sql(
        &home.path().join("formation.sqlite3"),
        "PRAGMA user_version = 999;",
    );
    let err_out = home.run(None, &["group", "show", "g-backup", "--json"], &[], b"");
    assert!(!err_out.status.success(), "{err_out:?}");
}

/// Criterion 1 & 3 + seats/handoff comment: replay yields no duplicate staffing, `duty.toml` edits
/// affect only the next group, identical seat IDs stay isolated across groups, and handoff reads
/// are unit-scoped, omit raw artifact bytes, and confer no authority.
#[test]
fn two_group_isolation_duty_pinning_replay_and_scoped_handoff_exports() {
    let home = Home::new();
    home.write_duty(DUTY);

    let first = home.ok_json(
        None,
        &[
            "group",
            "add",
            "--attempt",
            "open-a",
            "--scribe-id",
            "g-a",
            "--json",
        ],
        PLAN,
    );
    let replay = home.ok_json(
        None,
        &[
            "group",
            "add",
            "--attempt",
            "open-a",
            "--scribe-id",
            "g-a",
            "--json",
        ],
        PLAN,
    );
    assert_eq!(first["group"]["id"], replay["group"]["id"]);
    let seats_a = home.ok_json(None, &["roster", "list", "--group", "g-a", "--json"], b"");
    assert_eq!(seats_a["seats"].as_array().unwrap().len(), 8);

    // Edit duty.toml after opening `g-a`; `g-a` keeps its pinned digest, `g-b` gets the new one.
    let updated_duty = format!(
        "{}\n# edited for next group\n",
        std::str::from_utf8(DUTY).unwrap()
    );
    home.write_duty(updated_duty.as_bytes());
    home.ok_json(
        None,
        &[
            "group",
            "add",
            "--attempt",
            "open-b",
            "--scribe-id",
            "g-b",
            "--json",
        ],
        PLAN,
    );
    let duty_a = home.ok_json(
        None,
        &[
            "duty",
            "show",
            "orbit-lt",
            "--assigned",
            "--group",
            "g-a",
            "--json",
        ],
        b"",
    );
    let duty_b = home.ok_json(
        None,
        &[
            "duty",
            "show",
            "orbit-lt",
            "--assigned",
            "--group",
            "g-b",
            "--json",
        ],
        b"",
    );
    assert_ne!(duty_a[0]["digest"], duty_b[0]["digest"]);

    // Identical seat IDs in `g-a` and `g-b` stay isolated across joins, mail, and grants.
    home.ok_json(
        Some("ga-colonel"),
        &["mail", "join", "0-colonel", "--group", "g-a", "--json"],
        b"",
    );
    home.ok_json(
        Some("ga-orbit"),
        &["mail", "join", "orbit-lt", "--group", "g-a", "--json"],
        b"",
    );
    home.ok_json(
        Some("gb-orbit"),
        &["mail", "join", "orbit-lt", "--group", "g-b", "--json"],
        b"",
    );
    home.ok_json(
        Some("ga-colonel"),
        &[
            "mail",
            "send",
            "orbit-lt",
            "--group",
            "g-a",
            "--id",
            "same-id",
            "--body",
            "only for g-a",
            "--json",
        ],
        b"",
    );
    let inbox_a = home.ok_json(
        Some("ga-orbit"),
        &["mail", "inbox", "--group", "g-a", "--json"],
        b"",
    );
    let inbox_b = home.ok_json(
        Some("gb-orbit"),
        &["mail", "inbox", "--group", "g-b", "--json"],
        b"",
    );
    assert_eq!(inbox_a["messages"].as_array().unwrap().len(), 1);
    assert!(inbox_b["messages"].as_array().unwrap().is_empty());

    // Attach evidence to `g-a`'s orbit handoff, close `g-a`, and read from `g-b` scoped seats.
    let proof = home.root.path().join("scoped-handoff.log");
    fs::write(&proof, b"secret-free body that must not inline").unwrap();
    let art_id = evidence::save(
        &home.path(),
        "g-a",
        "orbit-lt",
        Some("ga-orbit"),
        &proof,
        None,
    );
    let evidence_ref = format!("g-a/{art_id}");
    home.ok_json(
        Some("ga-orbit"),
        &[
            "group",
            "handoff",
            "g-a",
            "--unit",
            "orbit",
            "--write",
            "--revision",
            "0",
            "--evidence",
            &evidence_ref,
            "--json",
        ],
        b"Orbit handoff ready.\n",
    );
    let store = HomeStore::open(&home.path()).unwrap();
    let ga_id = GroupId::try_new("g-a").unwrap();
    store
        .write(|tx| {
            tx.groups().close(
                &ga_id,
                &CloseGroup {
                    expected_revision: 1,
                    kind: GroupCloseKind::Verified,
                    actor: Some("general"),
                    reason: "transition fixture close",
                    successors: &[],
                    at: 50,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            )
        })
        .unwrap();

    // Open successor `g-c` from closed `g-a` and verify scoped handoff exports and no authority
    // replay.
    home.ok_terminal_json(
        &[
            "group",
            "add",
            "--attempt",
            "open-c",
            "--scribe-id",
            "g-c",
            "--from",
            "g-a",
            "--json",
        ],
        PLAN,
    );
    home.ok_json(
        Some("gc-orbit"),
        &["mail", "join", "orbit-lt", "--group", "g-c", "--json"],
        b"",
    );
    home.ok_json(
        Some("gc-scribe"),
        &["mail", "join", "scribe-lt", "--group", "g-c", "--json"],
        b"",
    );
    let scoped = home.ok_json(
        Some("gc-orbit"),
        &["group", "handoff", "g-a", "--unit", "orbit", "--json"],
        b"",
    );
    assert_eq!(scoped["drafts"].as_array().unwrap().len(), 1);
    let markdown = home.run(
        Some("gc-orbit"),
        &["group", "handoff", "g-a", "--unit", "orbit", "--markdown"],
        &[],
        b"",
    );
    assert!(markdown.status.success(), "{markdown:?}");
    let md_text = String::from_utf8(markdown.stdout).unwrap();
    assert!(md_text.contains(&evidence_ref));
    assert!(!md_text.contains("secret-free body that must not inline"));

    home.refused(
        Some("gc-scribe"),
        &["group", "handoff", "g-a", "--unit", "orbit", "--json"],
        b"",
        "group_handoff_refused",
    );
    // Reading a prior handoff grants zero authority on the successor group.
    let gc_grants = store
        .read()
        .unwrap()
        .group(&GroupId::try_new("g-c").unwrap())
        .unwrap()
        .grants()
        .active()
        .unwrap();
    assert!(gc_grants.is_empty());
}

/// Every removed command, option and setting is an ordinary usage error, and nothing is written.
#[test]
fn removed_forms_are_usage_errors_and_write_nothing() {
    let home = Home::new();
    let before = entries(&home.path());
    for args in [
        &["--cli-version", "1", "group", "list"][..],
        &["--cli-version", "2", "group", "list"],
        &["card", "show", "chief"],
        &["card", "set", "chief"],
        &["roster", "check"],
        &["roster", "apply"],
        &["roster", "close"],
        &["roster", "list", "--status", "active"],
        &["group", "import", "old"],
        &["mail", "who", "--room", "old"],
        &["mail", "who", "old"],
        &["status", "old"],
        &["watch", "list", "old"],
        &["grant", "list", "old"],
        &["rule", "list", "--room", "old"],
        &["house", "load", "old"],
        &["request", "list", "old"],
        &["request", "list", "--chief", "0-chief"],
        &["request", "reopen", "req-1", "--admiral"],
        &[
            "request",
            "settle",
            "req-1",
            "--option",
            "a",
            "--admiral",
            "--source",
            "chat",
        ],
    ] {
        let out = home.run(None, args, &[], b"");
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    }
    let oversized = vec![b'x'; 64 * 1024 + 1];
    for (args, input) in [
        (&["mail", "who"][..], &b""[..]),
        (
            &[
                "roster",
                "add",
                "orbit-sgt-1",
                "--rank",
                "sergeant",
                "--brief-stdin",
                "--json",
            ],
            oversized.as_slice(),
        ),
        (
            &["roster", "update", "orbit-sgt-1", "--brief-stdin", "--json"],
            oversized.as_slice(),
        ),
    ] {
        let setting = home.run(None, args, &[("FORMATION_ROOM", "old")], input);
        assert_eq!(setting.status.code(), Some(2), "{args:?}: {setting:?}");
        let error: Value = serde_json::from_slice(&setting.stderr).unwrap();
        assert_eq!(error["code"], "room_setting_removed", "{args:?}: {error}");
        assert!(error["error"].as_str().unwrap().contains("FORMATION_GROUP"));
    }
    assert_eq!(entries(&home.path()), before);
}
