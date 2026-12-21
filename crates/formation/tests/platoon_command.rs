//! End-to-end v2 transition matrix against archived and active legacy rooms, interim singleton
//! stores, `duty.toml`, backups, session routing and artifact-only group layout.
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
use formation_store::OpeningAttempt;
use formation_store::SessionId;
use formation_store::Store;
use formation_store::contract::ArtifactAuthorRequest;
use formation_store::contract::ArtifactOperationId;
use formation_store::contract::ArtifactSource;
use formation_store::contract::ArtifactVisibility;
use formation_store::contract::CloseGroup;
use formation_store::contract::GROUP_FORMAT_VERSION;
use formation_store::contract::GroupCloseKind;
use formation_store::contract::GroupIdentityRequest;
use formation_store::contract::GroupLifecycle;
use formation_store::contract::OpenGroup;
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

    fn sql_scalar(&self, db: &Path, query: &str) -> String {
        let mut command = self.root.command("python3");
        command.args([
            "-c",
            "import sqlite3, sys\n\
             conn = sqlite3.connect(sys.argv[1])\n\
             row = conn.execute(sys.argv[2]).fetchone()\n\
             conn.close()\n\
             print('' if row is None or row[0] is None else row[0], end='')",
            db.to_str().unwrap(),
            query,
        ]);
        let out = support::output_with_input(&mut command, self.root.path(), b"");
        assert!(out.status.success(), "{query}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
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

fn seed_closed_legacy_room(home: &Home, room: &str) -> PathBuf {
    let dir = home.path().join("rooms").join(room);
    private_dir(&dir);
    let store = Store::create(&dir).unwrap();
    store
        .write(|tx| {
            let session = SessionId::try_new("legacy-old-session").unwrap();
            tx.seats().bind("old-sgt", Some(&session))?;
            tx.messages()
                .insert("chief", "old-sgt", "pre-wal", "Preserved before WAL", 10)?;
            tx.close_room(20, "chief")
        })
        .unwrap();
    let seats_dir = dir.join("seats");
    private_dir(&seats_dir);
    let seat_dir = seats_dir.join("old-sgt");
    private_dir(&seat_dir);
    private_file(&seat_dir.join("brief.md"), b"legacy scratch brief");
    private_file(&seat_dir.join("mute"), b"legacy mute marker");
    private_file(&seat_dir.join("review.log"), b"verified review evidence\n");
    dir
}

/// Criterion 4: only legacy v1 join returns `seat_dir` and creates a seat directory. V2 join and
/// rebind create no group/seat/session folder, the first artifact creates only
/// `groups/<id>/artifacts/`, and imported scratch files never become live state.
#[test]
fn join_output_and_artifact_only_layout() {
    let home = Home::new();
    home.write_duty(DUTY);

    let legacy_json = home.ok_json(
        Some("legacy-join-sess"),
        &[
            "--cli-version",
            "1",
            "mail",
            "join",
            "chief",
            "--room",
            "legacy-room",
            "--json",
        ],
        b"",
    );
    let expected_dir = home.path().join("rooms/legacy-room/seats/chief");
    assert_eq!(legacy_json["seat_dir"], expected_dir.to_str().unwrap());
    assert!(expected_dir.is_dir());

    let legacy_human = home.run(
        Some("legacy-join-sess"),
        &[
            "--cli-version",
            "1",
            "mail",
            "join",
            "chief",
            "--room",
            "legacy-room",
        ],
        &[("FORMATION_FORMAT", "human")],
        b"",
    );
    assert!(legacy_human.status.success(), "{legacy_human:?}");
    let legacy_text = String::from_utf8(legacy_human.stdout).unwrap();
    assert!(legacy_text.contains("Seat folder:"), "{legacy_text}");

    // `mail join` refuses an unknown group and never opens one (#897), so open `g-layout` first.
    home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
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
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "orbit-lt",
            "--group",
            "g-layout",
            "--json",
        ],
        b"",
    );
    assert!(v2_first.get("seat_dir").is_none(), "{v2_first}");
    assert_eq!(v2_first["generation"], 1);
    assert_eq!(v2_first["rebound"], false);

    // Rebind the same seat to a new session: still no `seat_dir`, no group/seat/session folder.
    let v2_rebind = home.ok_json(
        Some("v2-join-sess-2"),
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "orbit-lt",
            "--group",
            "g-layout",
            "--json",
        ],
        b"",
    );
    assert!(v2_rebind.get("seat_dir").is_none(), "{v2_rebind}");
    assert_eq!(v2_rebind["rebound"], true);

    let v2_human = home.run(
        Some("v2-join-sess-2"),
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "orbit-lt",
            "--group",
            "g-layout",
        ],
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

    // Import a closed legacy room carrying a brief, a mute file, and one selected review log.
    let source = seed_closed_legacy_room(&home, "closed-scratch");
    let preview = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "import",
            "closed-scratch",
            "--json",
        ],
        b"",
    );
    let fingerprint = preview["fingerprint"].as_str().unwrap();
    let imported = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "import",
            "closed-scratch",
            "--confirm",
            "--fingerprint",
            fingerprint,
            "--evidence",
            "seats/old-sgt/review.log",
            "--json",
        ],
        b"",
    );
    assert_eq!(imported["artifacts"].as_object().unwrap().len(), 1);
    assert!(
        imported["artifacts"]
            .get("seats/old-sgt/review.log")
            .is_some()
    );
    assert_eq!(
        entries(&home.path().join("groups/closed-scratch")),
        ["artifacts"]
    );
    assert!(source.join("seats/old-sgt/brief.md").is_file());
    assert!(source.join("seats/old-sgt/mute").is_file());
    assert!(source.join("seats/old-sgt/review.log").is_file());
    assert!(!home.path().join("groups/closed-scratch/seats").exists());
}

/// Criteria 1 & 3 + seats/handoff comment: inject a crash during import of a closed room with
/// committed WAL rows. Retry restores one complete history with zero loss, zero duplicate routes,
/// zero revived authority, idempotent replay, and unavailable legacy handoff history.
#[test]
fn import_crash_with_wal_rows_preserves_history_without_revived_authority() {
    let home = Home::new();
    home.write_duty(DUTY);
    let source = seed_closed_legacy_room(&home, "wal-room");
    let source_db = source.join("inbox.sqlite3");

    // Seed `formation.sqlite3` so we can attach an abort trigger on `group_import`.
    home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "add",
            "--attempt",
            "seed",
            "--scribe-id",
            "g-seed",
            "--json",
        ],
        PLAN,
    );
    home.sql(
        &home.path().join("formation.sqlite3"),
        "CREATE TRIGGER fail_import_publish BEFORE INSERT ON group_import
         BEGIN SELECT RAISE(ABORT, 'injected import crash'); END;",
    );

    // Hold a reader open while committing one message so it lives in WAL when preview/import run.
    let mut script = home.root.command("python3");
    script.args([
        "-c",
        concat!(
            "import json, os, sqlite3, subprocess, sys\n",
            "db_path, bin_path, cwd, home_dir = sys.argv[1:]\n",
            "env = dict(os.environ)\n",
            "env['FORMATION_HOME'] = home_dir\n",
            "reader = sqlite3.connect(db_path)\n",
            "reader.execute('BEGIN')\n",
            "reader.execute('SELECT count(*) FROM messages').fetchone()\n",
            "writer = sqlite3.connect(db_path)\n",
            "writer.execute(\n",
            "    \"INSERT INTO messages(sender, recipient, id, body, sent, ack) \"\n",
            "    \"VALUES ('chief', 'old-sgt', 'wal-msg', 'Only in WAL', 11, 1)\"\n",
            ")\n",
            "writer.commit()\n",
            "writer.close()\n",
            "def run(args):\n",
            "    return subprocess.run([bin_path, '--cli-version', '2', *args], cwd=cwd, env=env,\n",
            "                          capture_output=True, text=True)\n",
            "prev = run(['group', 'import', 'wal-room', '--json'])\n",
            "assert prev.returncode == 0, prev.stderr\n",
            "preview = json.loads(prev.stdout)\n",
            "assert preview['counts']['messages'] == 2, preview\n",
            "crash = run(['group', 'import', 'wal-room', '--confirm',\n",
            "             '--fingerprint', preview['fingerprint'],\n",
            "             '--evidence', 'seats/old-sgt/review.log', '--json'])\n",
            "assert crash.returncode != 0, crash.stdout\n",
            "reader.rollback()\n",
            "reader.close()\n",
            "print(preview['fingerprint'], end='')",
        ),
        source_db.to_str().unwrap(),
        BIN,
        home.root.path().to_str().unwrap(),
        home.path().to_str().unwrap(),
    ]);
    let phase1 = support::output_with_input(&mut script, home.root.path(), b"");
    assert!(phase1.status.success(), "{phase1:?}");
    let fingerprint = String::from_utf8(phase1.stdout).unwrap();

    // Verify crash left no partial published group or manifest and kept the source intact.
    let db_path = home.path().join("formation.sqlite3");
    assert_eq!(
        home.sql_scalar(
            &db_path,
            "SELECT count(*) FROM group_import WHERE group_id = 'wal-room'"
        ),
        "0"
    );
    assert_eq!(
        home.sql_scalar(
            &db_path,
            "SELECT count(*) FROM group_record WHERE group_id = 'wal-room'"
        ),
        "0"
    );
    assert!(source.join("seats/old-sgt/review.log").is_file());

    // Clear the injected failure and retry with the same fingerprint.
    home.sql(&db_path, "DROP TRIGGER fail_import_publish;");
    let imported = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "import",
            "wal-room",
            "--confirm",
            "--fingerprint",
            &fingerprint,
            "--evidence",
            "seats/old-sgt/review.log",
            "--json",
        ],
        b"",
    );
    let replay = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "import",
            "wal-room",
            "--confirm",
            "--fingerprint",
            &fingerprint,
            "--evidence",
            "seats/old-sgt/review.log",
            "--json",
        ],
        b"",
    );
    assert_eq!(replay, imported);
    assert_eq!(
        home.sql_scalar(
            &db_path,
            "SELECT count(*) FROM group_import WHERE group_id = 'wal-room'"
        ),
        "1"
    );

    let store = HomeStore::open(&home.path()).unwrap();
    let group_id = GroupId::try_new("wal-room").unwrap();
    let view = store.read().unwrap();
    let group = view.group(&group_id).unwrap();
    assert!(matches!(
        group.record().lifecycle,
        GroupLifecycle::Closed(_)
    ));
    assert!(group.grants().active().unwrap().is_empty());
    assert!(
        view.session_route(&SessionId::try_new("legacy-old-session").unwrap())
            .unwrap()
            .is_none()
    );
    drop(view);

    // Restoring the archived snapshot keeps the committed WAL row verbatim.
    let restored = home.root.path().join("restored-wal-room");
    store.restore_imported_room(&group_id, &restored).unwrap();
    assert_eq!(
        home.sql_scalar(
            &restored.join("inbox.sqlite3"),
            "SELECT ack FROM messages WHERE id = 'wal-msg'"
        ),
        "1"
    );
    assert_eq!(
        home.sql_scalar(
            &restored.join("inbox.sqlite3"),
            "SELECT count(*) FROM messages"
        ),
        "2"
    );

    // Legacy room has no seats-and-handoff document: report unavailable, never synthesize one.
    let handoff = home.ok_terminal_json(
        &[
            "--cli-version",
            "2",
            "group",
            "handoff",
            "wal-room",
            "--json",
        ],
        b"",
    );
    assert_eq!(handoff["gaps"][0]["id"], "handoff-unavailable");
}

/// Interim singleton group store import, legacy-write fence, full-home backup/restore round-trip,
/// and fail-closed refusal on an unsupported future home schema version.
#[test]
fn interim_singleton_store_backup_restore_and_future_schema_guard() {
    let home = Home::new();
    home.write_duty(DUTY);
    let rooms = home.path().join("rooms");
    let attempts = home.path().join("attempts");
    let id = GroupId::try_new("singleton-1").unwrap();
    let attempt = OpeningAttempt::try_new("singleton-open").unwrap();
    let (singleton, _) = Store::open_group(
        &rooms,
        &attempts,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt,
            identity: GroupIdentityRequest::Local(Some(&id)),
            title: Some("Interim singleton"),
            actor: Some("old-colonel"),
            reason: "fixture open",
            at: 10,
            affected_ids: &[],
            evidence_refs: &[],
        },
    )
    .unwrap();
    let legacy_err = singleton
        .write(|tx| tx.close_room(15, "old-chief"))
        .unwrap_err();
    assert_eq!(legacy_err.code(), "legacy_write_fenced");
    singleton
        .write_group(|tx| {
            tx.group().close(&CloseGroup {
                expected_revision: 1,
                kind: GroupCloseKind::Verified,
                actor: Some("old-colonel"),
                reason: "fixture close",
                successors: &[],
                at: 20,
                affected_ids: &[],
                evidence_refs: &[],
            })
        })
        .unwrap();
    drop(singleton);

    let preview = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "import",
            "singleton-1",
            "--json",
        ],
        b"",
    );
    assert_eq!(preview["outcome"], "preview");
    let fp = preview["fingerprint"].as_str().unwrap();
    home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "import",
            "singleton-1",
            "--confirm",
            "--fingerprint",
            fp,
            "--json",
        ],
        b"",
    );
    let shown = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "show",
            "singleton-1",
            "--json",
        ],
        b"",
    );
    assert_eq!(shown["source"], "singleton_group");
    assert_eq!(shown["status"], "closed");
    assert_eq!(shown["title"], "Interim singleton");

    // Full-home backup/restore round-trip keeps the imported archive and a durable v2 artifact.
    home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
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
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "orbit-lt",
            "--group",
            "g-backup",
            "--json",
        ],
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
    assert!(
        restored_store
            .read()
            .unwrap()
            .import_manifest(&id)
            .unwrap()
            .is_some()
    );

    // Bumping SQLite user_version to an unsupported future schema fails closed without fallback.
    home.sql(
        &home.path().join("formation.sqlite3"),
        "PRAGMA user_version = 999;",
    );
    let err_out = home.run(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "show",
            "singleton-1",
            "--json",
        ],
        &[],
        b"",
    );
    assert!(!err_out.status.success(), "{err_out:?}");
}

/// Criterion 2: unversioned default stays v1, explicit `--cli-version 1|2` disambiguates
/// `roster list`/`show` and `completions`, v2 warns on stderr for legacy selectors while leaving
/// stdout JSON clean, and selector conflicts refuse before stdin/store access.
#[test]
fn versioned_cli_matrix_warnings_completions_and_selector_conflicts() {
    let home = Home::new();
    home.write_duty(DUTY);
    home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "group",
            "add",
            "--attempt",
            "cli-matrix",
            "--scribe-id",
            "g-cli",
            "--json",
        ],
        PLAN,
    );
    home.ok_json(
        Some("cli-legacy-sess"),
        &[
            "--cli-version",
            "1",
            "mail",
            "join",
            "chief",
            "--room",
            "cli-legacy",
            "--json",
        ],
        b"",
    );

    let default_list = home.ok_json(None, &["roster", "list", "--json"], b"");
    let v1_list = home.ok_json(
        None,
        &["--cli-version", "1", "roster", "list", "--json"],
        b"",
    );
    assert_eq!(default_list, v1_list);
    assert!(default_list.is_array());

    let v2_list = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "roster",
            "list",
            "--group",
            "g-cli",
            "--json",
        ],
        b"",
    );
    assert!(v2_list["seats"].is_array());

    // Repeatable rank name is refused in v2 `roster show`, while exact seat ID succeeds.
    home.refused(
        None,
        &[
            "--cli-version",
            "2",
            "roster",
            "show",
            "lieutenant",
            "--group",
            "g-cli",
            "--json",
        ],
        b"",
        "ambiguous_rank_lookup",
    );
    let shown_seat = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "roster",
            "show",
            "orbit-lt",
            "--group",
            "g-cli",
            "--json",
        ],
        b"",
    );
    assert_eq!(shown_seat["seat"], "orbit-lt");

    // V1-only actions refuse under v2; v2-only actions refuse under v1.
    for args in [
        vec!["--cli-version", "2", "card", "show", "chief", "--json"],
        vec!["--cli-version", "2", "roster", "check", "--json"],
        vec![
            "--cli-version",
            "2",
            "roster",
            "apply",
            "--group",
            "g-cli",
            "--json",
        ],
        vec![
            "--cli-version",
            "2",
            "roster",
            "close",
            "--group",
            "g-cli",
            "--json",
        ],
        vec![
            "--cli-version",
            "2",
            "roster",
            "list",
            "--status",
            "active",
            "--json",
        ],
    ] {
        home.refused(None, &args, b"", "unsupported_cli_version_action");
    }
    for args in [
        vec![
            "--cli-version",
            "1",
            "roster",
            "list",
            "--rank",
            "colonel",
            "--json",
        ],
        vec![
            "--cli-version",
            "1",
            "roster",
            "list",
            "--all-groups",
            "--json",
        ],
        vec!["--cli-version", "1", "roster", "add", "extra", "--json"],
    ] {
        let out = home.run(None, &args, &[], b"");
        assert!(!out.status.success(), "{args:?} unexpectedly succeeded");
    }

    // Legacy selectors warn on stderr under v2 while stdout JSON matches `--group`.
    let canon = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "status",
            "--group",
            "cli-legacy",
            "--as",
            "chief",
            "--json",
        ],
        b"",
    );
    for (args, env, needle) in [
        (
            vec![
                "--cli-version",
                "2",
                "status",
                "--room",
                "cli-legacy",
                "--as",
                "chief",
                "--json",
            ],
            vec![],
            "--room",
        ),
        (
            vec![
                "--cli-version",
                "2",
                "status",
                "cli-legacy",
                "--as",
                "chief",
                "--json",
            ],
            vec![],
            "ROOM",
        ),
        (
            vec!["--cli-version", "2", "status", "--as", "chief", "--json"],
            vec![("FORMATION_ROOM", "cli-legacy")],
            "FORMATION_ROOM",
        ),
    ] {
        let out = home.run(None, &args, &env, b"");
        assert!(out.status.success(), "{args:?}: {out:?}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains("warning:"), "{args:?}: {stderr}");
        assert!(stderr.contains(needle), "{args:?}: {stderr}");
        let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(parsed, canon, "{args:?}");
    }

    // Conflicting selectors refuse before reading stdin or opening storage.
    home.refused(
        None,
        &[
            "--cli-version",
            "2",
            "status",
            "--group",
            "g-cli",
            "--room",
            "cli-legacy",
            "--json",
        ],
        b"",
        "group_selector_conflict",
    );
    let env_conflict = home.run(
        None,
        &["--cli-version", "2", "status", "--json"],
        &[
            ("FORMATION_GROUP", "g-cli"),
            ("FORMATION_ROOM", "cli-legacy"),
        ],
        b"",
    );
    assert!(!env_conflict.status.success());
    let conflict_body: Value = serde_json::from_slice(&env_conflict.stderr).unwrap();
    assert_eq!(conflict_body["code"], "group_selector_conflict");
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
            "--cli-version",
            "2",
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
            "--cli-version",
            "2",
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
    let seats_a = home.ok_json(
        None,
        &[
            "--cli-version",
            "2",
            "roster",
            "list",
            "--group",
            "g-a",
            "--json",
        ],
        b"",
    );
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
            "--cli-version",
            "2",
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
            "--cli-version",
            "2",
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
            "--cli-version",
            "2",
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
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "0-colonel",
            "--group",
            "g-a",
            "--json",
        ],
        b"",
    );
    home.ok_json(
        Some("ga-orbit"),
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "orbit-lt",
            "--group",
            "g-a",
            "--json",
        ],
        b"",
    );
    home.ok_json(
        Some("gb-orbit"),
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "orbit-lt",
            "--group",
            "g-b",
            "--json",
        ],
        b"",
    );
    home.ok_json(
        Some("ga-colonel"),
        &[
            "--cli-version",
            "2",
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
        &[
            "--cli-version",
            "2",
            "mail",
            "inbox",
            "--group",
            "g-a",
            "--json",
        ],
        b"",
    );
    let inbox_b = home.ok_json(
        Some("gb-orbit"),
        &[
            "--cli-version",
            "2",
            "mail",
            "inbox",
            "--group",
            "g-b",
            "--json",
        ],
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
            "--cli-version",
            "2",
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
            "--cli-version",
            "2",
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
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "orbit-lt",
            "--group",
            "g-c",
            "--json",
        ],
        b"",
    );
    home.ok_json(
        Some("gc-scribe"),
        &[
            "--cli-version",
            "2",
            "mail",
            "join",
            "scribe-lt",
            "--group",
            "g-c",
            "--json",
        ],
        b"",
    );
    let scoped = home.ok_json(
        Some("gc-orbit"),
        &[
            "--cli-version",
            "2",
            "group",
            "handoff",
            "g-a",
            "--unit",
            "orbit",
            "--json",
        ],
        b"",
    );
    assert_eq!(scoped["drafts"].as_array().unwrap().len(), 1);
    let markdown = home.run(
        Some("gc-orbit"),
        &[
            "--cli-version",
            "2",
            "group",
            "handoff",
            "g-a",
            "--unit",
            "orbit",
            "--markdown",
        ],
        &[],
        b"",
    );
    assert!(markdown.status.success(), "{markdown:?}");
    let md_text = String::from_utf8(markdown.stdout).unwrap();
    assert!(md_text.contains(&evidence_ref));
    assert!(!md_text.contains("secret-free body that must not inline"));

    home.refused(
        Some("gc-scribe"),
        &[
            "--cli-version",
            "2",
            "group",
            "handoff",
            "g-a",
            "--unit",
            "orbit",
            "--json",
        ],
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
