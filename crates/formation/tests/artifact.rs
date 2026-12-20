//! Public CLI integration tests for v2 `formation --cli-version 2 artifact add|list|show`.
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
use formation_store::{GroupId, HomeStore, Store};
use serde_json::Value;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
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
            .env_remove("FORMATION_ROOM")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            command.env("CODEX_THREAD_ID", session);
        }
        command
    }

    fn run_v2(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Output {
        let mut command = self.command(session);
        command.args(["--cli-version", "2"]).args(args);
        support::output_with_input(&mut command, self.root.path(), input)
    }

    fn run_v2_in_home(
        &self,
        formation_home: &Path,
        session: Option<&str>,
        args: &[&str],
        input: &[u8],
    ) -> Output {
        let mut command = self.command(session);
        command
            .env("FORMATION_HOME", formation_home)
            .args(["--cli-version", "2"])
            .args(args);
        support::output_with_input(&mut command, self.root.path(), input)
    }

    fn run_v2_human(&self, session: Option<&str>, args: &[&str]) -> Output {
        let mut command = self.command(session);
        command
            .env("FORMATION_FORMAT", "human")
            .args(["--cli-version", "2"])
            .args(args);
        support::output_with_input(&mut command, self.root.path(), b"")
    }

    fn ok_v2(&self, session: Option<&str>, args: &[&str], input: &[u8]) -> Value {
        let out = self.run_v2(session, args, input);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn refused_v2(&self, session: Option<&str>, args: &[&str], code: &str) -> i32 {
        let out = self.run_v2(session, args, b"");
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}: {error}");
        out.status.code().unwrap()
    }

    fn open(&self, group_id: &str, attempt: &str) -> Value {
        self.ok_v2(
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

    fn join(&self, group_id: &str, seat: &str, session: Option<&str>) -> Value {
        self.ok_v2(
            session,
            &["mail", "join", seat, "--group", group_id, "--json"],
            b"",
        )
    }

    fn assert_no_legacy_or_seat_dirs(&self) {
        let dir = self.path();
        assert!(!dir.join("rooms").exists(), "rooms/ must not exist");
        assert!(!dir.join("sessions").exists(), "sessions/ must not exist");
        assert!(!dir.join("seats").exists(), "seats/ must not exist");
    }
}

fn mode_bits(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

fn audit_and_history_counts(home_dir: &Path, group_id: &str) -> (usize, usize) {
    let store = HomeStore::open(home_dir).unwrap();
    let snap = store.read_strict().unwrap();
    let gid = GroupId::try_new(group_id).unwrap();
    let history = snap.groups().history(&gid).unwrap().len();
    let audit = snap.group(&gid).unwrap().audit().list().unwrap().len();
    (history, audit)
}

#[test]
fn save_read_verify_after_deleting_scratch_and_raw_contents_stay_out_of_summaries() {
    let home = Home::new();
    home.open("g-23", "att-23");
    home.join("g-23", "orbit-sgt-1", Some("sess-23"));

    assert!(!home.path().join("groups").exists());
    home.assert_no_legacy_or_seat_dirs();
    let before_empty_reads = audit_and_history_counts(&home.path(), "g-23");

    // Reads on an empty group create no directories and append no events.
    let empty = home.ok_v2(
        Some("sess-23"),
        &["artifact", "list", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(empty["artifacts"].as_array().unwrap().len(), 0);
    assert_eq!(empty["references"].as_array().unwrap().len(), 0);
    assert_eq!(empty["content_inlined"], false);

    let matching_identity = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "list",
            "--group",
            "g-23",
            "--as",
            "orbit-sgt-1",
            "--json",
        ],
        b"",
    );
    assert_eq!(matching_identity["group"], "g-23");
    assert_eq!(matching_identity["artifacts"].as_array().unwrap().len(), 0);

    let empty_export = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "list",
            "--group",
            "g-23",
            "--export-refs",
            "--json",
        ],
        b"",
    );
    assert_eq!(empty_export["references"].as_array().unwrap().len(), 0);
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "show",
                "art-missing",
                "--group",
                "g-23",
                "--json"
            ],
            "artifact_not_found",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "show",
                "art-missing",
                "--group",
                "g-23",
                "--verify",
                "--json",
            ],
            "artifact_not_found",
        ),
        1
    );
    assert!(!home.path().join("groups").exists());
    assert_eq!(
        audit_and_history_counts(&home.path(), "g-23"),
        before_empty_reads
    );

    // Save a regular file from scratch using a relative path inside cwd.
    let scratch_rel = "verification.log";
    let scratch = home.root.path().join(scratch_rel);
    let raw_sentinel = "RAW_VERIFICATION_SENTINEL_7c41d9\ncheck=ok\n";
    std::fs::write(&scratch, raw_sentinel).unwrap();

    let add_out = home.run_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            "./verification.log",
            "--group",
            "g-23",
            "--as",
            "orbit-sgt-1",
            "--visibility",
            "handoff",
            "--operation-id",
            "op-save-1",
            "--task",
            "task-42",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    assert!(add_out.status.success(), "{add_out:?}");
    assert!(add_out.stderr.is_empty(), "{add_out:?}");
    let add_text = String::from_utf8(add_out.stdout).unwrap();
    assert!(!add_text.contains("RAW_VERIFICATION_SENTINEL_7c41d9"));
    let added: Value = serde_json::from_str(&add_text).unwrap();
    let artifact_id = added["artifact_id"].as_str().unwrap().to_owned();
    assert_eq!(added["action"], "created");
    assert_eq!(added["group"], "g-23");
    assert_eq!(added["status"], "ready");
    assert_eq!(added["visibility"], "handoff");
    assert_eq!(added["file_name"], "verification.log");
    assert_eq!(added["author"], "orbit-sgt-1");
    assert_eq!(added["attribution"]["kind"], "verified_seat");
    assert_eq!(added["attribution"]["seat_id"], "orbit-sgt-1");
    assert_eq!(added["attribution"]["occupant_generation"], 1);
    assert_eq!(added["attribution"]["session_id"], "sess-23");
    assert_eq!(added["task_ref"], "task-42");
    assert_eq!(added["group_revision"], 1);
    assert_eq!(added["content_inlined"], false);
    assert_eq!(added["restricted"], false);
    assert_eq!(added["redacted"], false);
    assert_eq!(added["grants_authority"], false);
    assert_eq!(added["grants_routes"], false);
    assert_eq!(added["reference"]["group"], "g-23");
    assert_eq!(added["reference"]["artifact_id"], artifact_id);
    assert_eq!(added["reference"]["content_inlined"], false);

    // Verify private 0700 directory tree and 0400 stored artifact file.
    let groups_dir = home.path().join("groups");
    let group_dir = groups_dir.join("g-23");
    let artifacts_dir = group_dir.join("artifacts");

    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "list",
                "--group",
                group_dir.to_str().unwrap(),
                "--json",
            ],
            "invalid_group_id",
        ),
        2
    );

    let artifact_dir = artifacts_dir.join(&artifact_id);
    let stored_file = artifact_dir.join("verification.log");
    assert_eq!(mode_bits(&groups_dir), 0o700);
    assert_eq!(mode_bits(&group_dir), 0o700);
    assert_eq!(mode_bits(&artifacts_dir), 0o700);
    assert_eq!(mode_bits(&artifact_dir), 0o700);
    assert_eq!(mode_bits(&stored_file), 0o400);
    home.assert_no_legacy_or_seat_dirs();

    // Idempotent retry reconciles the same artifact ID.
    let retry = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            "./verification.log",
            "--group",
            "g-23",
            "--visibility",
            "handoff",
            "--operation-id",
            "op-save-1",
            "--task",
            "task-42",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    assert_eq!(retry["action"], "reconciled");
    assert_eq!(retry["artifact_id"], artifact_id);

    // Delete scratch file before listing and verifying by ID.
    std::fs::remove_file(&scratch).unwrap();
    assert!(!scratch.exists());

    let before_reads = audit_and_history_counts(&home.path(), "g-23");

    let list_json = home.ok_v2(
        Some("sess-23"),
        &["artifact", "list", "--group", "g-23", "--json"],
        b"",
    );
    assert!(
        !list_json
            .to_string()
            .contains("RAW_VERIFICATION_SENTINEL_7c41d9")
    );
    assert_eq!(list_json["artifacts"].as_array().unwrap().len(), 1);
    assert_eq!(list_json["references"].as_array().unwrap().len(), 1);

    let list_human = home.run_v2_human(Some("sess-23"), &["artifact", "list", "--group", "g-23"]);
    assert!(list_human.status.success(), "{list_human:?}");
    let list_human_text = String::from_utf8(list_human.stdout).unwrap();
    assert!(list_human_text.contains(&artifact_id));
    assert!(list_human_text.contains("orbit-sgt-1#gen1"));
    assert!(!list_human_text.contains("RAW_VERIFICATION_SENTINEL_7c41d9"));

    let show_verified = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "show",
            &artifact_id,
            "--group",
            "g-23",
            "--verify",
            "--json",
        ],
        b"",
    );
    assert!(
        !show_verified
            .to_string()
            .contains("RAW_VERIFICATION_SENTINEL_7c41d9")
    );
    assert_eq!(show_verified["verified"], true);
    assert_eq!(
        show_verified["verified_byte_size"],
        u64::try_from(raw_sentinel.len()).unwrap()
    );
    assert_eq!(show_verified["verified_sha256"], added["sha256"]);
    assert_eq!(show_verified["content_inlined"], false);

    let show_human = home.run_v2_human(
        Some("sess-23"),
        &[
            "artifact",
            "show",
            &artifact_id,
            "--group",
            "g-23",
            "--verify",
        ],
    );
    assert!(show_human.status.success(), "{show_human:?}");
    let show_human_text = String::from_utf8(show_human.stdout).unwrap();
    assert!(show_human_text.contains("verified      yes"));
    assert!(show_human_text.contains("content       not inlined"));
    assert!(!show_human_text.contains("RAW_VERIFICATION_SENTINEL_7c41d9"));

    // Read and verify commands never append audit or history events.
    assert_eq!(audit_and_history_counts(&home.path(), "g-23"), before_reads);
}

#[test]
fn cross_group_access_denial_successor_citation_and_real_seat_checks() {
    let home = Home::new();
    home.open("g-23", "att-23");
    home.open("g-24", "att-24");
    home.join("g-23", "orbit-sgt-1", Some("sess-23"));
    home.join("g-24", "orbit-sgt-1", Some("sess-24"));
    home.join("g-23", "scribe-lt", None);

    let private_file = home.root.path().join("private.log");
    let handoff_file = home.root.path().join("handoff.log");
    std::fs::write(&private_file, b"PRIVATE_BODY_DO_NOT_LEAK\n").unwrap();
    std::fs::write(&handoff_file, b"HANDOFF_BODY_DO_NOT_LEAK\n").unwrap();

    // Default visibility for local files is group_private.
    let priv_added = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            private_file.to_str().unwrap(),
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(priv_added["visibility"], "group_private");
    let private_id = priv_added["artifact_id"].as_str().unwrap().to_owned();

    let handoff_added = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            handoff_file.to_str().unwrap(),
            "--group",
            "g-23",
            "--visibility",
            "handoff",
            "--json",
        ],
        b"",
    );
    let handoff_id = handoff_added["artifact_id"].as_str().unwrap().to_owned();
    std::fs::remove_file(&handoff_file).unwrap();

    let restricted_added = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            "--restricted-ref",
            "vault://restricted/CASE_99_TOKEN",
            "--name",
            "case-99.ref",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let restricted_id = restricted_added["artifact_id"].as_str().unwrap().to_owned();

    // Seat in g-24 cannot save to g-23 or read g-23 under normal scope.
    let cross_file = home.root.path().join("cross.log");
    std::fs::write(&cross_file, b"untouched\n").unwrap();
    assert_eq!(
        home.refused_v2(
            Some("sess-24"),
            &[
                "artifact",
                "add",
                cross_file.to_str().unwrap(),
                "--group",
                "g-23",
                "--json",
            ],
            "artifact_unauthorized",
        ),
        1
    );
    assert_eq!(std::fs::read(&cross_file).unwrap(), b"untouched\n");

    for args in [
        vec!["artifact", "list", "--group", "g-23", "--json"],
        vec!["artifact", "show", &private_id, "--group", "g-23", "--json"],
        vec![
            "artifact",
            "show",
            &handoff_id,
            "--group",
            "g-23",
            "--verify",
            "--json",
        ],
        vec![
            "artifact",
            "show",
            &restricted_id,
            "--group",
            "g-23",
            "--json",
        ],
    ] {
        assert_eq!(
            home.refused_v2(Some("sess-24"), &args, "artifact_unauthorized"),
            1
        );
    }

    // Successor citation from g-24 reads and verifies only handoff artifacts from g-23.
    let succ_list = home.ok_v2(
        Some("sess-24"),
        &[
            "artifact",
            "list",
            "--group",
            "g-23",
            "--successor",
            "--json",
        ],
        b"",
    );
    assert_eq!(succ_list["successor_scope"], true);
    let listed = succ_list["artifacts"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["artifact_id"], handoff_id);

    let succ_show = home.ok_v2(
        Some("sess-24"),
        &[
            "artifact",
            "show",
            &handoff_id,
            "--group",
            "g-23",
            "--successor",
            "--verify",
            "--json",
        ],
        b"",
    );
    assert_eq!(succ_show["verified"], true);
    assert_eq!(succ_show["successor_scope"], true);
    assert_eq!(succ_show["attribution"]["seat_id"], "orbit-sgt-1");
    assert!(!home.path().join("groups").join("g-24").exists());

    // Successor citation refuses group_private, restricted_reference, and same-group targets.
    assert_eq!(
        home.refused_v2(
            Some("sess-24"),
            &[
                "artifact",
                "show",
                &private_id,
                "--group",
                "g-23",
                "--successor",
                "--json",
            ],
            "artifact_unauthorized",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            Some("sess-24"),
            &[
                "artifact",
                "show",
                &restricted_id,
                "--group",
                "g-23",
                "--successor",
                "--json",
            ],
            "artifact_unauthorized",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            Some("sess-24"),
            &[
                "artifact",
                "list",
                "--group",
                "g-24",
                "--successor",
                "--json",
            ],
            "artifact_unauthorized",
        ),
        1
    );

    // Real seat/session guardrails: unbound session, --as spoofing, private, and sessionless seat.
    assert_eq!(
        home.refused_v2(
            Some("sess-unbound"),
            &["artifact", "list", "--group", "g-23", "--json"],
            "unauthorized_session",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact", "list", "--group", "g-23", "--as", "orbit-lt", "--json",
            ],
            "unauthorized_session",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact", "list", "--group", "g-23", "--as", "general", "--json",
            ],
            "reserved_seat",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            None,
            &[
                "artifact",
                "add",
                cross_file.to_str().unwrap(),
                "--group",
                "g-23",
                "--as",
                "orbit-sgt-1",
                "--json",
            ],
            "artifact_unauthorized",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            None,
            &[
                "artifact", "list", "--group", "g-23", "--as", "private", "--json",
            ],
            "private_no_seat",
        ),
        1
    );

    // Sessionless joined seat can save and read with --as.
    let sessionless = home.ok_v2(
        None,
        &[
            "artifact",
            "add",
            cross_file.to_str().unwrap(),
            "--group",
            "g-23",
            "--as",
            "scribe-lt",
            "--json",
        ],
        b"",
    );
    assert_eq!(sessionless["attribution"]["seat_id"], "scribe-lt");
    assert!(sessionless["attribution"]["session_id"].is_null());
}

#[test]
fn corrupted_incomplete_records_private_permissions_and_original_preservation() {
    let home = Home::new();
    home.open("g-23", "att-23");
    home.join("g-23", "orbit-sgt-1", Some("sess-23"));

    let first_file = home.root.path().join("first.log");
    let retry_file = home.root.path().join("retry.log");
    std::fs::write(&first_file, b"first payload\n").unwrap();
    std::fs::write(&retry_file, b"retry payload\n").unwrap();

    let first = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            first_file.to_str().unwrap(),
            "--group",
            "g-23",
            "--operation-id",
            "op-first",
            "--json",
        ],
        b"",
    );
    let first_id = first["artifact_id"].as_str().unwrap().to_owned();

    // Force an incomplete (failed) record by making groups/g-23/artifacts read-only during publish.
    let artifacts_dir = home.path().join("groups").join("g-23").join("artifacts");
    std::fs::set_permissions(&artifacts_dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    let fail_code = home.refused_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            retry_file.to_str().unwrap(),
            "--group",
            "g-23",
            "--operation-id",
            "op-incomplete",
            "--json",
        ],
        "artifact_file",
    );
    std::fs::set_permissions(&artifacts_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fail_code, 1);
    // Original source file must remain completely untouched on failure.
    assert_eq!(std::fs::read(&retry_file).unwrap(), b"retry payload\n");

    // Failed record is visible in list/show, excluded from export refs and refused by --verify.
    let failed_list = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact", "list", "--group", "g-23", "--status", "failed", "--json",
        ],
        b"",
    );
    let failed_items = failed_list["artifacts"].as_array().unwrap();
    assert_eq!(failed_items.len(), 1);
    let failed_id = failed_items[0]["artifact_id"].as_str().unwrap().to_owned();
    assert_eq!(failed_items[0]["status"], "failed");
    assert!(failed_items[0]["last_error"].as_str().is_some());
    assert_eq!(failed_list["references"].as_array().unwrap().len(), 0);

    let export = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "list",
            "--group",
            "g-23",
            "--export-refs",
            "--json",
        ],
        b"",
    );
    assert_eq!(export["references"].as_array().unwrap().len(), 1);
    assert_eq!(export["references"][0]["artifact_id"], first_id);

    let failed_show = home.ok_v2(
        Some("sess-23"),
        &["artifact", "show", &failed_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(failed_show["status"], "failed");
    assert_eq!(failed_show["verified"], false);
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact", "show", &failed_id, "--group", "g-23", "--verify", "--json",
            ],
            "artifact_not_ready",
        ),
        1
    );

    // Retry with the same operation ID reconciles the failed intent into a ready artifact.
    let reconciled = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            retry_file.to_str().unwrap(),
            "--group",
            "g-23",
            "--operation-id",
            "op-incomplete",
            "--json",
        ],
        b"",
    );
    assert_eq!(reconciled["action"], "reconciled");
    assert_eq!(reconciled["artifact_id"], failed_id);
    assert_eq!(reconciled["status"], "ready");
    assert!(reconciled["last_error"].is_null());

    let verified_reconciled = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact", "show", &failed_id, "--group", "g-23", "--verify", "--json",
        ],
        b"",
    );
    assert_eq!(verified_reconciled["verified"], true);

    // Widened directory and file permissions fail --verify and recover once restored.
    let first_dir = artifacts_dir.join(&first_id);
    let first_stored = first_dir.join("first.log");
    std::fs::set_permissions(&first_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact", "show", &first_id, "--group", "g-23", "--verify", "--json",
            ],
            "artifact_verification_failed",
        ),
        1
    );
    std::fs::set_permissions(&first_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

    std::fs::set_permissions(&first_stored, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact", "show", &first_id, "--group", "g-23", "--verify", "--json",
            ],
            "artifact_verification_failed",
        ),
        1
    );
    std::fs::set_permissions(&first_stored, std::fs::Permissions::from_mode(0o400)).unwrap();
    let recovered = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact", "show", &first_id, "--group", "g-23", "--verify", "--json",
        ],
        b"",
    );
    assert_eq!(recovered["verified"], true);

    // Corrupted bytes on disk fail --verify.
    std::fs::set_permissions(&first_stored, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&first_stored, b"corrupted payload\n").unwrap();
    std::fs::set_permissions(&first_stored, std::fs::Permissions::from_mode(0o400)).unwrap();
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact", "show", &first_id, "--group", "g-23", "--verify", "--json",
            ],
            "artifact_verification_failed",
        ),
        1
    );

    // Unsafe inputs (symlink, traversal, FIFO, conflicting operation-id) refuse & preserve files.
    let link_path = home.root.path().join("link.log");
    symlink(&first_file, &link_path).unwrap();
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "add",
                link_path.to_str().unwrap(),
                "--group",
                "g-23",
                "--json",
            ],
            "init_conflict",
        ),
        1
    );
    assert_eq!(std::fs::read(&first_file).unwrap(), b"first payload\n");

    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "add",
                "../escape.log",
                "--group",
                "g-23",
                "--json",
            ],
            "invalid_artifact_input",
        ),
        2
    );

    let fifo_path = home.root.path().join("pipe.fifo");
    let fifo_c = CString::new(fifo_path.as_os_str().as_bytes()).unwrap();
    // SAFETY: `fifo_c` is a valid NUL-terminated path inside this test's temporary root.
    assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "add",
                fifo_path.to_str().unwrap(),
                "--group",
                "g-23",
                "--json",
            ],
            "init_conflict",
        ),
        1
    );
    assert!(fifo_path.exists());

    // Conflicting operation-id reuse refuses without altering either file.
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "add",
                retry_file.to_str().unwrap(),
                "--group",
                "g-23",
                "--operation-id",
                "op-first",
                "--json",
            ],
            "artifact_conflict",
        ),
        1
    );
    assert_eq!(std::fs::read(&retry_file).unwrap(), b"retry payload\n");
}

#[test]
fn redacted_restricted_references_never_leak_and_create_no_directories() {
    let home = Home::new();
    home.open("g-23", "att-23");
    home.join("g-23", "orbit-sgt-1", Some("sess-23"));

    let secret_ref = "vault://prod/audit/SUPER_SECRET_REF_7744";
    let digest = "a".repeat(64);
    let add_out = home.run_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            "--restricted-ref",
            secret_ref,
            "--name",
            "audit.ref",
            "--byte-size",
            "512",
            "--sha256",
            &digest,
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert!(add_out.status.success(), "{add_out:?}");
    let add_text = String::from_utf8(add_out.stdout).unwrap();
    assert!(!add_text.contains("SUPER_SECRET_REF_7744"));
    let added: Value = serde_json::from_str(&add_text).unwrap();
    let artifact_id = added["artifact_id"].as_str().unwrap().to_owned();
    assert_eq!(added["visibility"], "restricted_reference");
    assert_eq!(added["restricted"], true);
    assert_eq!(added["redacted"], true);
    assert_eq!(added["opaque_ref"], "[redacted]");
    assert_eq!(added["reference"]["opaque_ref"], "[redacted]");
    assert_eq!(added["reference"]["restricted"], true);
    assert_eq!(added["reference"]["redacted"], true);
    assert_eq!(added["content_inlined"], false);
    assert!(!home.path().join("groups").exists());

    for args in [
        vec!["artifact", "list", "--group", "g-23", "--json"],
        vec![
            "artifact",
            "list",
            "--group",
            "g-23",
            "--export-refs",
            "--json",
        ],
        vec![
            "artifact",
            "show",
            &artifact_id,
            "--group",
            "g-23",
            "--json",
        ],
        vec![
            "artifact",
            "show",
            &artifact_id,
            "--group",
            "g-23",
            "--verify",
            "--json",
        ],
    ] {
        let out = home.run_v2(Some("sess-23"), &args, b"");
        assert!(out.status.success(), "{args:?}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(!stdout.contains("SUPER_SECRET_REF_7744"), "{args:?}");
        assert!(!stderr.contains("SUPER_SECRET_REF_7744"), "{args:?}");
        assert!(stdout.contains("[redacted]"), "{args:?}: {stdout}");
        if args.contains(&"--verify") {
            let parsed: Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(parsed["status"], "ready");
            assert_eq!(parsed["visibility"], "restricted_reference");
            assert_eq!(parsed["restricted"], true);
            assert_eq!(parsed["redacted"], true);
            assert_eq!(parsed["opaque_ref"], "[redacted]");
            assert_eq!(parsed["byte_size"], 512);
            assert_eq!(parsed["sha256"], digest);
            assert_eq!(parsed["verified"], false);
            assert!(parsed["verified_byte_size"].is_null(), "{parsed}");
            assert!(parsed["verified_sha256"].is_null(), "{parsed}");
        }
    }

    for args in [
        vec!["artifact", "list", "--group", "g-23", "--export-refs"],
        vec![
            "artifact",
            "show",
            &artifact_id,
            "--group",
            "g-23",
            "--verify",
        ],
    ] {
        let out = home.run_v2_human(Some("sess-23"), &args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(!stdout.contains("SUPER_SECRET_REF_7744"), "{args:?}");
        assert!(stdout.contains("[redacted]"), "{args:?}: {stdout}");
        if args.contains(&"--verify") {
            assert!(stdout.contains("status        ready"), "{stdout}");
            assert!(
                stdout.contains("verified      no (external reference; recorded metadata only)"),
                "{stdout}"
            );
            assert!(
                stdout.contains("size          512 bytes (recorded)"),
                "{stdout}"
            );
            assert!(
                stdout.contains(&format!("sha256        {digest} (recorded)")),
                "{stdout}"
            );
        }
    }

    // Restricted reference never creates groups/ even after --verify.
    assert!(!home.path().join("groups").exists());

    // Invalid visibility/source combinations fail with usage exit 2.
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "add",
                "--restricted-ref",
                "vault://x",
                "--group",
                "g-23",
                "--json",
            ],
            "invalid_artifact_input",
        ),
        2
    );
    assert_eq!(
        home.refused_v2(
            Some("sess-23"),
            &[
                "artifact",
                "add",
                "--restricted-ref",
                "vault://x",
                "--name",
                "x.ref",
                "--visibility",
                "handoff",
                "--group",
                "g-23",
                "--json",
            ],
            "invalid_artifact_input",
        ),
        2
    );
}

#[test]
fn two_successive_occupants_of_same_seat_keep_immutable_metadata_without_seat_dirs() {
    let home = Home::new();
    home.open("g-23", "att-23");

    // Occupant 1 joins orbit-sgt-1 (generation 1) and saves evidence.
    let join1 = home.join("g-23", "orbit-sgt-1", Some("sess-occ-1"));
    assert_eq!(join1["generation"], 1);

    let log1 = home.root.path().join("occ1.log");
    std::fs::write(&log1, b"occupant one evidence\n").unwrap();
    let art1 = home.ok_v2(
        Some("sess-occ-1"),
        &[
            "artifact",
            "add",
            log1.to_str().unwrap(),
            "--group",
            "g-23",
            "--visibility",
            "handoff",
            "--json",
        ],
        b"",
    );
    let art1_id = art1["artifact_id"].as_str().unwrap().to_owned();
    assert_eq!(art1["attribution"]["seat_id"], "orbit-sgt-1");
    assert_eq!(art1["attribution"]["occupant_generation"], 1);
    assert_eq!(art1["attribution"]["session_id"], "sess-occ-1");

    // Occupant 2 replaces orbit-sgt-1 (generation 2).
    let join2 = home.join("g-23", "orbit-sgt-1", Some("sess-occ-2"));
    assert_eq!(join2["generation"], 2);
    assert_eq!(join2["replaced_session"], "sess-occ-1");

    // Displaced occupant 1 is refused on both reads and writes.
    assert_eq!(
        home.refused_v2(
            Some("sess-occ-1"),
            &["artifact", "list", "--group", "g-23", "--json"],
            "unauthorized_session",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            Some("sess-occ-1"),
            &[
                "artifact",
                "add",
                log1.to_str().unwrap(),
                "--group",
                "g-23",
                "--json",
            ],
            "unauthorized_session",
        ),
        1
    );

    // Occupant 2 saves evidence under generation 2.
    let log2 = home.root.path().join("occ2.log");
    std::fs::write(&log2, b"occupant two evidence\n").unwrap();
    let art2 = home.ok_v2(
        Some("sess-occ-2"),
        &[
            "artifact",
            "add",
            log2.to_str().unwrap(),
            "--group",
            "g-23",
            "--visibility",
            "handoff",
            "--json",
        ],
        b"",
    );
    let art2_id = art2["artifact_id"].as_str().unwrap().to_owned();
    assert_eq!(art2["attribution"]["seat_id"], "orbit-sgt-1");
    assert_eq!(art2["attribution"]["occupant_generation"], 2);
    assert_eq!(art2["attribution"]["session_id"], "sess-occ-2");

    // Remove scratch files and confirm zero seat filesystem directories exist.
    std::fs::remove_file(&log1).unwrap();
    std::fs::remove_file(&log2).unwrap();
    home.assert_no_legacy_or_seat_dirs();

    // Listing and verified reads show both occupants' distinct immutable metadata.
    let list = home.ok_v2(
        Some("sess-occ-2"),
        &["artifact", "list", "--group", "g-23", "--json"],
        b"",
    );
    let rows = list["artifacts"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let first_row = rows
        .iter()
        .find(|row| row["artifact_id"] == art1_id)
        .unwrap();
    let second_row = rows
        .iter()
        .find(|row| row["artifact_id"] == art2_id)
        .unwrap();
    assert_eq!(first_row["attribution"]["seat_id"], "orbit-sgt-1");
    assert_eq!(first_row["attribution"]["occupant_generation"], 1);
    assert_eq!(first_row["attribution"]["session_id"], "sess-occ-1");
    assert_eq!(second_row["attribution"]["seat_id"], "orbit-sgt-1");
    assert_eq!(second_row["attribution"]["occupant_generation"], 2);
    assert_eq!(second_row["attribution"]["session_id"], "sess-occ-2");

    // Retire the seat; operator inspection still verifies both artifacts with immutable metadata.
    let _ = home.ok_v2(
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
    assert_eq!(
        home.refused_v2(
            Some("sess-occ-2"),
            &["artifact", "show", &art2_id, "--group", "g-23", "--json"],
            "unauthorized_session",
        ),
        1
    );

    let op1 = home.ok_v2(
        None,
        &[
            "artifact", "show", &art1_id, "--group", "g-23", "--verify", "--json",
        ],
        b"",
    );
    let op2 = home.ok_v2(
        None,
        &[
            "artifact", "show", &art2_id, "--group", "g-23", "--verify", "--json",
        ],
        b"",
    );
    assert_eq!(op1["verified"], true);
    assert_eq!(op1["attribution"]["occupant_generation"], 1);
    assert_eq!(op1["attribution"]["session_id"], "sess-occ-1");
    assert_eq!(op2["verified"], true);
    assert_eq!(op2["attribution"]["occupant_generation"], 2);
    assert_eq!(op2["attribution"]["session_id"], "sess-occ-2");
    home.assert_no_legacy_or_seat_dirs();
}

#[test]
fn backup_and_restore_roundtrip_verifies_through_cli() {
    let home = Home::new();
    home.open("g-23", "att-23");
    home.join("g-23", "orbit-sgt-1", Some("sess-23"));

    let scratch = home.root.path().join("evidence.log");
    std::fs::write(&scratch, b"durable evidence for restore\n").unwrap();
    let added = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            scratch.to_str().unwrap(),
            "--group",
            "g-23",
            "--visibility",
            "handoff",
            "--json",
        ],
        b"",
    );
    let artifact_id = added["artifact_id"].as_str().unwrap().to_owned();
    let restricted = home.ok_v2(
        Some("sess-23"),
        &[
            "artifact",
            "add",
            "--restricted-ref",
            "vault://restore/SECRET_TOKEN_88",
            "--name",
            "restore.ref",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let restricted_id = restricted["artifact_id"].as_str().unwrap().to_owned();
    std::fs::remove_file(&scratch).unwrap();

    // Back up database and artifact tree together against one manifest.
    let backup_dir = home.root.path().join("backup-home");
    let store = HomeStore::open(&home.path()).unwrap();
    let manifest = store.backup_home(&backup_dir, 1_766_200_000).unwrap();
    assert_eq!(manifest.artifacts.len(), 2);

    // Corrupt the live copy and confirm CLI --verify detects the damage.
    let live_file = home
        .path()
        .join("groups")
        .join("g-23")
        .join("artifacts")
        .join(&artifact_id)
        .join("evidence.log");
    std::fs::set_permissions(&live_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&live_file, b"tampered").unwrap();
    std::fs::set_permissions(&live_file, std::fs::Permissions::from_mode(0o400)).unwrap();
    assert_eq!(
        home.refused_v2(
            None,
            &[
                "artifact",
                "show",
                &artifact_id,
                "--group",
                "g-23",
                "--verify",
                "--json",
            ],
            "artifact_verification_failed",
        ),
        1
    );

    // Restore into a fresh directory and verify both artifacts through the public CLI.
    let restored_dir = home.root.path().join("restored-home");
    let report = HomeStore::restore_home(&backup_dir, &restored_dir).unwrap();
    assert_eq!(report.verified_file_artifacts, 1);
    assert_eq!(report.verified_restricted_references, 1);

    let restored_show = home.run_v2_in_home(
        &restored_dir,
        None,
        &[
            "artifact",
            "show",
            &artifact_id,
            "--group",
            "g-23",
            "--verify",
            "--json",
        ],
        b"",
    );
    assert!(restored_show.status.success(), "{restored_show:?}");
    let parsed: Value = serde_json::from_slice(&restored_show.stdout).unwrap();
    assert_eq!(parsed["verified"], true);
    assert_eq!(parsed["sha256"], added["sha256"]);
    assert_eq!(parsed["attribution"]["seat_id"], "orbit-sgt-1");

    let restored_ref = home.run_v2_in_home(
        &restored_dir,
        None,
        &[
            "artifact",
            "show",
            &restricted_id,
            "--group",
            "g-23",
            "--verify",
            "--json",
        ],
        b"",
    );
    assert!(restored_ref.status.success(), "{restored_ref:?}");
    let ref_text = String::from_utf8(restored_ref.stdout).unwrap();
    assert!(!ref_text.contains("SECRET_TOKEN_88"));
    let ref_parsed: Value = serde_json::from_str(&ref_text).unwrap();
    assert_eq!(ref_parsed["status"], "ready");
    assert_eq!(ref_parsed["verified"], false);
    assert!(ref_parsed["verified_byte_size"].is_null(), "{ref_parsed}");
    assert!(ref_parsed["verified_sha256"].is_null(), "{ref_parsed}");
    assert_eq!(ref_parsed["opaque_ref"], "[redacted]");
}

#[test]
fn legacy_room_refusal_and_v2_selector_contract() {
    let home = Home::new();
    home.open("g-23", "att-23");

    // Create a legacy room under rooms/legacy-1 without converting it.
    let legacy_dir = home.path().join("rooms").join("legacy-1");
    let legacy_store = Store::create(&legacy_dir).unwrap();
    legacy_store
        .write(|tx| tx.seats().bind("0-chief", None).map(|_| ()))
        .unwrap();

    assert_eq!(
        home.refused_v2(
            None,
            &["artifact", "list", "--group", "legacy-1", "--json"],
            "legacy_writer",
        ),
        1
    );
    assert_eq!(
        home.refused_v2(
            None,
            &[
                "artifact", "list", "--group", "g-23", "--room", "g-23", "--json",
            ],
            "group_selector_conflict",
        ),
        2
    );

    // Deprecated --room emits STD-01 R35 warning on stderr while keeping stdout JSON clean.
    let warn_out = home.run_v2(None, &["artifact", "list", "--room", "g-23", "--json"], b"");
    assert!(warn_out.status.success(), "{warn_out:?}");
    let stderr = String::from_utf8(warn_out.stderr).unwrap();
    assert!(stderr.contains("warning: --room is deprecated under --cli-version 2"));
    let parsed: Value = serde_json::from_slice(&warn_out.stdout).unwrap();
    assert_eq!(parsed["group"], "g-23");
}
