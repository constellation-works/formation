//! Exercise the per-home versioned `formation.sqlite3` store and compatibility readers.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up, inspects and verifies fixture files; production code uses cw_fs"
)]

use cw_base::Kind;
use cw_sqlite::rusqlite::Connection;
use formation_store::contract::{
    CloseGroup, CompatRoomEntry, GROUP_FORMAT_VERSION, GroupChangeKind, GroupCloseKind, GroupId,
    GroupIdOrigin, GroupIdentityRequest, GroupLifecycle, GroupLifecycleState, GroupTransition,
    GroupUpdate, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo, OpenGroup, OpenGroupOutcome,
    OpeningAttempt, StoreFormat,
};
use formation_store::{HomeStore, SessionId, Store};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

fn list_entries(dir: &Path) -> Result<Vec<String>, std::io::Error> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

#[test]
fn open_two_groups_and_replay_crashed_open_against_one_private_home_db()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let missing_err = HomeStore::open(&home_dir)
        .err()
        .ok_or("missing home dir should fail HomeStore::open")?;
    assert_eq!(missing_err.kind(), Kind::NotFound);
    assert_eq!(missing_err.code(), "home_not_found");

    let home = HomeStore::create(&home_dir)?;
    let no_db_err = HomeStore::open(&home_dir)
        .err()
        .ok_or("home dir without formation.sqlite3 should fail HomeStore::open")?;
    assert_eq!(no_db_err.kind(), Kind::NotFound);
    assert_eq!(no_db_err.code(), "home_not_found");
    assert!(home.compat_rooms()?.is_empty());
    assert!(!home_dir.join("rooms").exists());

    assert_eq!(home.root(), home_dir.as_path());
    assert_eq!(home.db_path(), home_dir.join(HOME_DB_FILENAME));
    home.preflight()?;

    let scribe_id = GroupId::try_new("g-23")?;
    let scribe_attempt = OpeningAttempt::try_new("order-scribe-1")?;
    let scribe_affected = vec!["battalion".to_owned(), "orbit".to_owned()];
    let scribe_evidence = vec!["order-doc-1".to_owned()];
    let scribe_open = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &scribe_attempt,
        identity: GroupIdentityRequest::Scribe(&scribe_id),
        title: Some("orbit, formation"),
        actor: Some("0-colonel"),
        reason: "initial scribe order",
        at: 1000,
        affected_ids: &scribe_affected,
        evidence_refs: &scribe_evidence,
    };

    // Simulate a crash before commit: write transaction rolls back with zero partial rows.
    let crashed_before_commit = home.write(|tx| {
        let _ = tx.groups().open(&scribe_open)?;
        Err::<(), cw_base::Error>(cw_base::Error::new(
            Kind::Io,
            "simulated_crash",
            std::io::Error::other("simulated crash before commit"),
        ))
    });
    assert!(crashed_before_commit.is_err());
    let snap = home.read()?;
    assert_eq!(
        snap.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 1,
        }
    );
    assert!(snap.groups().list()?.is_empty());
    assert_eq!(snap.groups().opening_attempt(&scribe_attempt)?, None);
    assert!(snap.groups().history(&scribe_id)?.is_empty());
    drop(snap);

    // Replay after pre-commit crash creates the Scribe group cleanly at revision 1.
    let scribe_created = match home.open_group(&scribe_open)? {
        OpenGroupOutcome::Created(record) => record,
        OpenGroupOutcome::Resumed(record) => {
            return Err(format!("expected Created, got Resumed({})", record.id).into());
        }
    };
    assert_eq!(scribe_created.id, scribe_id);
    assert_eq!(scribe_created.id_origin, GroupIdOrigin::Scribe);
    assert_eq!(scribe_created.revision, 1);
    assert_eq!(scribe_created.lifecycle, GroupLifecycle::Active);

    // Open a second group with transactional local ID allocation against the same home DB.
    let local_attempt = OpeningAttempt::try_new("order-local-1")?;
    let local_affected = vec!["scribe".to_owned()];
    let local_open = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &local_attempt,
        identity: GroupIdentityRequest::Local(None),
        title: Some("local defense shift"),
        actor: Some("0-colonel"),
        reason: "initial local order",
        at: 1010,
        affected_ids: &local_affected,
        evidence_refs: &[],
    };
    let local_created = match home.open_group(&local_open)? {
        OpenGroupOutcome::Created(record) => record,
        OpenGroupOutcome::Resumed(record) => {
            return Err(format!("expected Created, got Resumed({})", record.id).into());
        }
    };
    assert!(local_created.id.as_str().starts_with("local-"));
    assert_eq!(local_created.id_origin, GroupIdOrigin::Local);
    assert_eq!(local_created.revision, 1);

    // Private permissions on home dir (0700) and formation.sqlite3 (0600), and zero room DBs,
    // attempt pointer files, session pointers or group directories created.
    let dir_mode = std::fs::metadata(&home_dir)?.permissions().mode() & 0o777;
    let db_mode = std::fs::metadata(home.db_path())?.permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(db_mode, 0o600);
    let top_entries = list_entries(&home_dir)?;
    for entry in &top_entries {
        assert!(
            matches!(
                entry.as_str(),
                "formation.sqlite3" | "formation.sqlite3-wal" | "formation.sqlite3-shm"
            ),
            "unexpected file or directory created in Formation home: {entry}"
        );
    }
    assert!(!home_dir.join("rooms").exists());
    assert!(!home_dir.join("attempts").exists());
    assert!(!home_dir.join("sessions").exists());
    assert!(!home_dir.join("groups").exists());

    // Advance g-23 to revision 2 (mutating its title), then simulate a post-commit crash replay
    // of both opening attempts against a freshly opened HomeStore handle at a later timestamp.
    let scribe_rev2 = home.write(|tx| {
        tx.groups().update(
            &scribe_id,
            &GroupUpdate {
                expected_revision: 1,
                kind: GroupChangeKind::Update,
                title: Some(Some("orbit, formation, canon")),
                actor: Some("0-colonel"),
                reason: "expand scope",
                at: 1020,
                affected_ids: &["canon".to_owned()],
                evidence_refs: &[],
            },
        )
    })?;
    assert_eq!(scribe_rev2.revision, 2);
    drop(home);

    let reopened = HomeStore::open(&home_dir)?;
    let scribe_retry = OpenGroup {
        at: 1050,
        ..scribe_open
    };
    assert_eq!(
        reopened.open_group(&scribe_retry)?,
        OpenGroupOutcome::Resumed(scribe_rev2.clone())
    );

    let local_retry = OpenGroup {
        at: 1055,
        ..local_open
    };
    assert_eq!(
        reopened.open_group(&local_retry)?,
        OpenGroupOutcome::Resumed(local_created.clone())
    );

    let local_retry_explicit = OpenGroup {
        identity: GroupIdentityRequest::Local(Some(&local_created.id)),
        at: 1060,
        ..local_open
    };
    assert_eq!(
        reopened.open_group(&local_retry_explicit)?,
        OpenGroupOutcome::Resumed(local_created.clone())
    );

    let final_snap = reopened.read_strict()?;
    assert_eq!(
        final_snap.groups().list()?,
        vec![scribe_rev2, local_created]
    );
    assert_eq!(final_snap.groups().history(&scribe_id)?.len(), 2);
    Ok(())
}

#[test]
fn reject_conflicting_plans_identities_unsupported_versions_and_invalid_paths()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;

    // Invalid paths: empty, relative, parent traversal and non-UTF-8.
    for bad in [
        PathBuf::from(""),
        PathBuf::from("relative/home"),
        root.path().join("sub").join("..").join("escape"),
    ] {
        let create_err = HomeStore::create(&bad)
            .err()
            .ok_or("invalid path should be refused by HomeStore::create")?;
        assert_eq!(create_err.kind(), Kind::Usage);
        assert_eq!(create_err.code(), "invalid_home_path");

        let open_err = HomeStore::open(&bad)
            .err()
            .ok_or("invalid path should be refused by HomeStore::open")?;
        assert_eq!(open_err.kind(), Kind::Usage);
        assert_eq!(open_err.code(), "invalid_home_path");
    }

    let mut raw_bytes = root.path().as_os_str().as_bytes().to_vec();
    raw_bytes.extend_from_slice(b"/bad-\xff-home");
    let non_utf8 = PathBuf::from(std::ffi::OsStr::from_bytes(&raw_bytes));
    let non_utf8_err = HomeStore::create(&non_utf8)
        .err()
        .ok_or("non-UTF-8 path should be refused")?;
    assert_eq!(non_utf8_err.kind(), Kind::Usage);
    assert_eq!(non_utf8_err.code(), "invalid_home_path");

    // Regular file as home root, symlink as home root and loose permissions on home dir / DB.
    let file_as_home = root.path().join("not-a-dir");
    std::fs::write(&file_as_home, b"plain file")?;
    assert!(HomeStore::create(&file_as_home).is_err());

    let real_dir = root.path().join("real-home");
    std::fs::create_dir(&real_dir)?;
    std::fs::set_permissions(&real_dir, std::fs::Permissions::from_mode(0o700))?;
    let symlink_home = root.path().join("link-home");
    symlink(&real_dir, &symlink_home)?;
    let link_err = HomeStore::create(&symlink_home)
        .err()
        .ok_or("symlink home directory should be refused")?;
    assert_eq!(link_err.kind(), Kind::Refused);

    let loose_dir = root.path().join("loose-home");
    std::fs::create_dir(&loose_dir)?;
    std::fs::set_permissions(&loose_dir, std::fs::Permissions::from_mode(0o755))?;
    let loose_dir_err = HomeStore::create(&loose_dir)
        .err()
        .ok_or("0755 home directory should be refused")?;
    assert_eq!(loose_dir_err.kind(), Kind::Refused);

    let symlink_db_home = root.path().join("symlink-db-home");
    std::fs::create_dir(&symlink_db_home)?;
    std::fs::set_permissions(&symlink_db_home, std::fs::Permissions::from_mode(0o700))?;
    let dummy_target = root.path().join("dummy.sqlite3");
    std::fs::write(&dummy_target, b"")?;
    symlink(&dummy_target, symlink_db_home.join(HOME_DB_FILENAME))?;
    let link_db_err = HomeStore::create(&symlink_db_home)
        .err()
        .ok_or("symlink formation.sqlite3 should be refused")?;
    assert_eq!(link_db_err.kind(), Kind::Refused);

    // Unsupported requested group format version fails before creating formation.sqlite3.
    let home_dir = root.path().join("valid-home");
    let home = HomeStore::create(&home_dir)?;
    let g23 = GroupId::try_new("g-23")?;
    let g24 = GroupId::try_new("g-24")?;
    let attempt_one = OpeningAttempt::try_new("attempt-1")?;
    let attempt_two = OpeningAttempt::try_new("attempt-2")?;
    let base_affected = vec!["orbit".to_owned()];
    let base_evidence = vec!["plan-1".to_owned()];

    for bad_version in [0, 1, 3, 99] {
        let err = home
            .open_group(&OpenGroup {
                format_version: bad_version,
                opening_attempt: &attempt_one,
                identity: GroupIdentityRequest::Scribe(&g23),
                title: Some("initial scope"),
                actor: Some("0-colonel"),
                reason: "open",
                at: 100,
                affected_ids: &base_affected,
                evidence_refs: &base_evidence,
            })
            .err()
            .ok_or("unsupported group format version should fail")?;
        assert_eq!(err.kind(), Kind::Incompatible);
        assert_eq!(err.code(), "unsupported_group_format");
    }
    assert!(!home.db_path().exists());

    // Open g-23 cleanly.
    let base_open = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt_one,
        identity: GroupIdentityRequest::Scribe(&g23),
        title: Some("initial scope"),
        actor: Some("0-colonel"),
        reason: "initial order",
        at: 200,
        affected_ids: &base_affected,
        evidence_refs: &base_evidence,
    };
    let created = home.open_group(&base_open)?.into_record();

    // Conflicting identities on the same or colliding attempt are refused with zero side effects.
    let diff_id = home
        .open_group(&OpenGroup {
            identity: GroupIdentityRequest::Scribe(&g24),
            ..base_open
        })
        .err()
        .ok_or("same attempt with different group id should fail")?;
    assert_eq!(diff_id.kind(), Kind::Refused);
    assert_eq!(diff_id.code(), "group_identity_conflict");

    let diff_origin = home
        .open_group(&OpenGroup {
            identity: GroupIdentityRequest::Local(None),
            ..base_open
        })
        .err()
        .ok_or("same attempt with different origin should fail")?;
    assert_eq!(diff_origin.kind(), Kind::Refused);
    assert_eq!(diff_origin.code(), "group_identity_conflict");

    let id_collision = home
        .open_group(&OpenGroup {
            opening_attempt: &attempt_two,
            ..base_open
        })
        .err()
        .ok_or("different attempt colliding on g-23 should fail")?;
    assert_eq!(id_collision.kind(), Kind::Refused);
    assert_eq!(id_collision.code(), "group_identity_conflict");

    // Conflicting plans on the same opening attempt and identity are refused with zero side
    // effects.
    let other_affected = vec!["formation".to_owned()];
    let other_evidence = vec!["plan-2".to_owned()];
    let conflicting_plans = [
        OpenGroup {
            title: Some("different scope"),
            ..base_open
        },
        OpenGroup {
            reason: "different reason",
            ..base_open
        },
        OpenGroup {
            actor: Some("other-colonel"),
            ..base_open
        },
        OpenGroup {
            affected_ids: &other_affected,
            ..base_open
        },
        OpenGroup {
            evidence_refs: &other_evidence,
            ..base_open
        },
    ];
    for conflicting in conflicting_plans {
        let err = home
            .open_group(&conflicting)
            .err()
            .ok_or("conflicting opening plan should fail")?;
        assert_eq!(err.kind(), Kind::Refused);
        assert_eq!(err.code(), "group_plan_conflict");
    }

    // Invalid compat room names are rejected.
    for bad_room in ["", "../escape", "a/b", "bad.room"] {
        let err = home
            .compat_room(bad_room)
            .err()
            .ok_or("invalid compat room name should fail")?;
        assert_eq!(err.kind(), Kind::Usage);
        assert_eq!(err.code(), "invalid_home_path");
    }

    // Loose permissions on formation.sqlite3 are refused.
    std::fs::set_permissions(home.db_path(), std::fs::Permissions::from_mode(0o644))?;
    assert_eq!(
        HomeStore::open(&home_dir)
            .err()
            .ok_or("0644 formation.sqlite3 should fail open")?
            .kind(),
        Kind::Refused
    );
    std::fs::set_permissions(home.db_path(), std::fs::Permissions::from_mode(0o600))?;

    // Unsupported stored home_store.format_version = 99 refuses reads and writes cleanly.
    let conn = Connection::open(home.db_path())?;
    conn.execute(
        "UPDATE home_store SET format_version = 99 WHERE singleton = 1",
        [],
    )?;
    drop(conn);

    let home_fmt_read_err = home
        .read()
        .err()
        .ok_or("unsupported home_store.format_version must fail read")?;
    assert_eq!(home_fmt_read_err.kind(), Kind::Incompatible);
    assert_eq!(home_fmt_read_err.code(), "unsupported_home_format");

    let home_fmt_write_err = home
        .write(|_| Ok(()))
        .err()
        .ok_or("unsupported home_store.format_version must fail write")?;
    assert_eq!(home_fmt_write_err.kind(), Kind::Incompatible);
    assert_eq!(home_fmt_write_err.code(), "unsupported_home_format");

    let conn = Connection::open(home.db_path())?;
    conn.execute(
        "UPDATE home_store SET format_version = ?1 WHERE singleton = 1",
        [HOME_FORMAT_VERSION],
    )?;
    // Unsupported stored group_record.format_version = 99 refuses group reads and writes.
    conn.execute(
        "UPDATE group_record SET format_version = 99 WHERE group_id = 'g-23'",
        [],
    )?;
    drop(conn);

    let group_fmt_err = home
        .read()?
        .groups()
        .get(&g23)
        .err()
        .ok_or("unsupported group_record.format_version must fail get")?;
    assert_eq!(group_fmt_err.kind(), Kind::Incompatible);
    assert_eq!(group_fmt_err.code(), "unsupported_group_format");

    let group_hist_err = home
        .read()?
        .groups()
        .history(&g23)
        .err()
        .ok_or("unsupported group_record.format_version must fail history")?;
    assert_eq!(group_hist_err.kind(), Kind::Incompatible);

    let conn = Connection::open(home.db_path())?;
    conn.execute(
        "UPDATE group_record SET format_version = ?1 WHERE group_id = 'g-23'",
        [GROUP_FORMAT_VERSION],
    )?;
    // Future SQLite PRAGMA user_version = 99 refuses preflight, read and write.
    conn.execute_batch("PRAGMA user_version = 99;")?;
    drop(conn);

    assert_eq!(
        home.preflight()
            .err()
            .ok_or("future user_version must fail preflight")?
            .kind(),
        Kind::Incompatible
    );
    assert_eq!(
        home.read()
            .err()
            .ok_or("future user_version must fail read")?
            .kind(),
        Kind::Incompatible
    );
    assert_eq!(
        home.write(|_| Ok(()))
            .err()
            .ok_or("future user_version must fail write")?
            .kind(),
        Kind::Incompatible
    );

    // Restoring user_version = 1 proves every refused call left the last committed snapshot
    // completely intact.
    let conn = Connection::open(home.db_path())?;
    conn.execute_batch("PRAGMA user_version = 1;")?;
    drop(conn);

    let verified = HomeStore::open(&home_dir)?;
    let snap = verified.read()?;
    assert_eq!(snap.groups().list()?, vec![created]);
    assert_eq!(snap.groups().history(&g23)?.len(), 1);
    drop(snap);

    // A non-home SQLite database at formation.sqlite3 (missing home_store metadata) fails as
    // corrupt instead of silently operating on foreign tables.
    let foreign_dir = root.path().join("foreign-db-home");
    std::fs::create_dir(&foreign_dir)?;
    std::fs::set_permissions(&foreign_dir, std::fs::Permissions::from_mode(0o700))?;
    let foreign_db = foreign_dir.join(HOME_DB_FILENAME);
    let foreign_conn = Connection::open(&foreign_db)?;
    foreign_conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE unrelated(id INTEGER PRIMARY KEY) STRICT;
         PRAGMA user_version = 1;",
    )?;
    drop(foreign_conn);
    std::fs::set_permissions(&foreign_db, std::fs::Permissions::from_mode(0o600))?;
    let foreign_home = HomeStore::open(&foreign_dir)?;
    let foreign_err = foreign_home
        .read()
        .err()
        .ok_or("missing home_store table must fail read as corrupt")?;
    assert_eq!(foreign_err.kind(), Kind::Corrupt);
    assert_eq!(foreign_err.code(), "home_corrupt");
    Ok(())
}

#[test]
fn isolate_identical_revisions_lifecycle_changes_and_opening_attempts_across_groups()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;

    let alpha = GroupId::try_new("g-alpha")?;
    let beta = GroupId::try_new("g-beta")?;
    let attempt_alpha = OpeningAttempt::try_new("attempt-alpha")?;
    let attempt_beta = OpeningAttempt::try_new("attempt-beta")?;

    let alpha_rev1 = home
        .open_group(&OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt_alpha,
            identity: GroupIdentityRequest::Scribe(&alpha),
            title: Some("alpha shift"),
            actor: Some("colonel-a"),
            reason: "open alpha",
            at: 100,
            affected_ids: &["orbit".to_owned()],
            evidence_refs: &["ev-a-1".to_owned()],
        })?
        .into_record();
    let beta_rev1 = home
        .open_group(&OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt_beta,
            identity: GroupIdentityRequest::Scribe(&beta),
            title: Some("beta shift"),
            actor: Some("colonel-b"),
            reason: "open beta",
            at: 101,
            affected_ids: &["formation".to_owned()],
            evidence_refs: &["ev-b-1".to_owned()],
        })?
        .into_record();
    assert_eq!((alpha_rev1.revision, beta_rev1.revision), (1, 1));

    // Both groups advance to revision 2 concurrently without revision collision.
    let alpha_rev2 = home.write(|tx| {
        tx.groups().update(
            &alpha,
            &GroupUpdate {
                expected_revision: 1,
                kind: GroupChangeKind::Apply,
                title: None,
                actor: Some("colonel-a"),
                reason: "staff alpha",
                at: 110,
                affected_ids: &["orbit-lt".to_owned()],
                evidence_refs: &["ev-a-2".to_owned()],
            },
        )
    })?;
    let beta_rev2 = home.write(|tx| {
        tx.groups().update(
            &beta,
            &GroupUpdate {
                expected_revision: 1,
                kind: GroupChangeKind::Apply,
                title: None,
                actor: Some("colonel-b"),
                reason: "staff beta",
                at: 111,
                affected_ids: &["formation-lt".to_owned()],
                evidence_refs: &["ev-b-2".to_owned()],
            },
        )
    })?;
    assert_eq!((alpha_rev2.revision, beta_rev2.revision), (2, 2));

    // Diverging lifecycles at identical revision 3: alpha suspends while beta stays active.
    let alpha_rev3 = home.write(|tx| {
        tx.groups().suspend(
            &alpha,
            &GroupTransition {
                expected_revision: 2,
                actor: Some("general"),
                reason: "hold alpha pickups",
                at: 120,
                affected_ids: &["g-alpha".to_owned()],
                evidence_refs: &["ev-a-3".to_owned()],
            },
        )
    })?;
    let beta_rev3 = home.write(|tx| {
        tx.groups().update(
            &beta,
            &GroupUpdate {
                expected_revision: 2,
                kind: GroupChangeKind::Apply,
                title: Some(Some("beta active scope")),
                actor: Some("colonel-b"),
                reason: "reinforce beta",
                at: 121,
                affected_ids: &["formation-sgt-1".to_owned()],
                evidence_refs: &["ev-b-3".to_owned()],
            },
        )
    })?;
    assert_eq!(alpha_rev3.lifecycle.state(), GroupLifecycleState::Suspended);
    assert_eq!(beta_rev3.lifecycle.state(), GroupLifecycleState::Active);

    // Apply is refused on suspended alpha while beta still accepts Apply.
    let alpha_apply_err = home
        .write(|tx| {
            tx.groups().update(
                &alpha,
                &GroupUpdate {
                    expected_revision: 3,
                    kind: GroupChangeKind::Apply,
                    title: None,
                    actor: Some("colonel-a"),
                    reason: "must fail while suspended",
                    at: 125,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            )
        })
        .err()
        .ok_or("apply on suspended alpha should fail")?;
    assert_eq!(alpha_apply_err.code(), "group_state");

    // Alpha updates metadata at rev 4, resumes at rev 5; beta closes incomplete at rev 4.
    let alpha_rev4 = home.write(|tx| {
        tx.groups().update(
            &alpha,
            &GroupUpdate {
                expected_revision: 3,
                kind: GroupChangeKind::Update,
                title: Some(Some("alpha paused note")),
                actor: Some("colonel-a"),
                reason: "annotate pause",
                at: 130,
                affected_ids: &["g-alpha".to_owned()],
                evidence_refs: &[],
            },
        )
    })?;
    let beta_closed = home.write(|tx| {
        tx.groups().close(
            &beta,
            &CloseGroup {
                expected_revision: 3,
                kind: GroupCloseKind::Incomplete,
                actor: Some("colonel-b"),
                reason: "hand off beta",
                successors: &["next-colonel-b".to_owned()],
                at: 131,
                affected_ids: &["g-beta".to_owned()],
                evidence_refs: &["handoff-b-4".to_owned()],
            },
        )
    })?;
    assert_eq!(alpha_rev4.revision, 4);
    assert_eq!(beta_closed.revision, 4);
    assert_eq!(beta_closed.lifecycle.state(), GroupLifecycleState::Closed);

    // Closed beta refuses further writes while alpha resumes and later closes verified.
    let beta_mut_err = home
        .write(|tx| {
            tx.groups().update(
                &beta,
                &GroupUpdate {
                    expected_revision: 4,
                    kind: GroupChangeKind::Update,
                    title: Some(Some("late write")),
                    actor: Some("colonel-b"),
                    reason: "must fail after close",
                    at: 135,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            )
        })
        .err()
        .ok_or("closed beta should refuse writes")?;
    assert_eq!(beta_mut_err.code(), "group_state");

    let alpha_rev5 = home.write(|tx| {
        tx.groups().resume(
            &alpha,
            &GroupTransition {
                expected_revision: 4,
                actor: Some("general"),
                reason: "resume alpha",
                at: 140,
                affected_ids: &["g-alpha".to_owned()],
                evidence_refs: &[],
            },
        )
    })?;
    assert_eq!(alpha_rev5.lifecycle, GroupLifecycle::Active);

    // Stale revision on alpha fails without touching beta or alpha's rev 5.
    let stale_err = home
        .write(|tx| {
            tx.groups().close(
                &alpha,
                &CloseGroup {
                    expected_revision: 4,
                    kind: GroupCloseKind::Verified,
                    actor: Some("colonel-a"),
                    reason: "stale close",
                    successors: &[],
                    at: 145,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            )
        })
        .err()
        .ok_or("stale revision on alpha should fail")?;
    assert_eq!(stale_err.code(), "stale_group_revision");

    let alpha_closed = home.write(|tx| {
        tx.groups().close(
            &alpha,
            &CloseGroup {
                expected_revision: 5,
                kind: GroupCloseKind::Verified,
                actor: Some("colonel-a"),
                reason: "completed alpha",
                successors: &[],
                at: 150,
                affected_ids: &["g-alpha".to_owned()],
                evidence_refs: &["handoff-a-6".to_owned()],
            },
        )
    })?;
    assert_eq!(alpha_closed.revision, 6);
    drop(home);

    // Verify complete isolation across reopen: records, opening attempts, history and paging.
    let reopened = HomeStore::open(&home_dir)?;
    let snap = reopened.read_strict()?;
    assert_eq!(snap.groups().get(&alpha)?, Some(alpha_closed.clone()));
    assert_eq!(snap.groups().get(&beta)?, Some(beta_closed.clone()));
    assert_eq!(
        snap.groups().by_opening_attempt(&attempt_alpha)?,
        Some(alpha_closed)
    );
    assert_eq!(
        snap.groups().by_opening_attempt(&attempt_beta)?,
        Some(beta_closed)
    );

    let alpha_history = snap.groups().history(&alpha)?;
    let beta_history = snap.groups().history(&beta)?;
    assert_eq!(
        alpha_history
            .iter()
            .map(|entry| (entry.group_id.as_str(), entry.revision, entry.kind))
            .collect::<Vec<_>>(),
        vec![
            ("g-alpha", 1, GroupChangeKind::Open),
            ("g-alpha", 2, GroupChangeKind::Apply),
            ("g-alpha", 3, GroupChangeKind::Suspend),
            ("g-alpha", 4, GroupChangeKind::Update),
            ("g-alpha", 5, GroupChangeKind::Resume),
            ("g-alpha", 6, GroupChangeKind::Close),
        ]
    );
    assert_eq!(
        beta_history
            .iter()
            .map(|entry| (entry.group_id.as_str(), entry.revision, entry.kind))
            .collect::<Vec<_>>(),
        vec![
            ("g-beta", 1, GroupChangeKind::Open),
            ("g-beta", 2, GroupChangeKind::Apply),
            ("g-beta", 3, GroupChangeKind::Apply),
            ("g-beta", 4, GroupChangeKind::Close),
        ]
    );

    let alpha_page = snap.groups().history_page(&alpha, Some(2), 2)?;
    assert_eq!(
        alpha_page
            .iter()
            .map(|entry| (entry.group_id.as_str(), entry.revision))
            .collect::<Vec<_>>(),
        vec![("g-alpha", 3), ("g-alpha", 4)]
    );
    let beta_page = snap.groups().history_page(&beta, Some(1), 2)?;
    assert_eq!(
        beta_page
            .iter()
            .map(|entry| (entry.group_id.as_str(), entry.revision))
            .collect::<Vec<_>>(),
        vec![("g-beta", 2), ("g-beta", 3)]
    );
    assert!(snap.groups().history_page(&alpha, None, 0)?.is_empty());
    let missing = GroupId::try_new("g-missing")?;
    assert_eq!(snap.groups().get(&missing)?, None);
    assert!(snap.groups().history(&missing)?.is_empty());
    drop(snap);

    let missing_update_err = reopened
        .write(|tx| {
            tx.groups().update(
                &missing,
                &GroupUpdate {
                    expected_revision: 1,
                    kind: GroupChangeKind::Update,
                    title: None,
                    actor: None,
                    reason: "missing group",
                    at: 160,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            )
        })
        .err()
        .ok_or("updating an unknown group should fail with group_not_found")?;
    assert_eq!(missing_update_err.kind(), Kind::NotFound);
    assert_eq!(missing_update_err.code(), "group_not_found");
    Ok(())
}

#[test]
fn legacy_rooms_and_interim_singleton_files_stay_readable_and_unmodified()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("formation-home");
    let rooms_dir = home_dir.join("rooms");
    let attempts_dir = home_dir.join("attempts");
    let sessions_dir = home_dir.join("sessions");

    // 1. Seed a legacy pre-group room at schema version 32 (no group_record/group_history).
    let legacy_root = rooms_dir.join("legacy-shift");
    let legacy_store = Store::create(&legacy_root)?;
    let session = SessionId::try_new("legacy-sess-1")?;
    legacy_store.write(|tx| {
        tx.seats().bind("0-chief", Some(&session))?;
        tx.messages()
            .insert("0-chief", "admiral", "m-1", "Legacy shift note.", 400)?;
        tx.close_room(450, "0-chief")
    })?;
    drop(legacy_store);
    let legacy_db_path = legacy_root.join("inbox.sqlite3");
    let conn = Connection::open(&legacy_db_path)?;
    conn.execute_batch(
        "DROP TABLE group_history;
         DROP TABLE group_record;
         PRAGMA user_version = 32;",
    )?;
    drop(conn);
    // Warm up WAL sidecars so strict compatibility reads need not recreate them.
    let _ = Store::open(&legacy_root)?.read()?;

    // Record a legacy session pointer file.
    let session_hold = Store::lock_session(&sessions_dir, &session)?;
    session_hold.record("legacy-shift")?;
    drop(session_hold);

    // 2. Seed an interim singleton group_record store via Store::open_group.
    let interim_id = GroupId::try_new("interim-g23")?;
    let interim_attempt = OpeningAttempt::try_new("interim-attempt-1")?;
    let (interim_store, interim_created) = Store::open_group(
        &rooms_dir,
        &attempts_dir,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &interim_attempt,
            identity: GroupIdentityRequest::Scribe(&interim_id),
            title: Some("interim singleton group"),
            actor: Some("0-colonel"),
            reason: "shipped interim group",
            at: 500,
            affected_ids: &["orbit".to_owned()],
            evidence_refs: &["interim-ev-1".to_owned()],
        },
    )?;
    assert_eq!(interim_created.record().revision, 1);
    let interim_rev2 = interim_store.write_group(|tx| {
        tx.group().update(&GroupUpdate {
            expected_revision: 1,
            kind: GroupChangeKind::Update,
            title: Some(Some("interim singleton rev 2")),
            actor: Some("0-colonel"),
            reason: "interim update",
            at: 510,
            affected_ids: &["interim-g23".to_owned()],
            evidence_refs: &[],
        })
    })?;
    drop(interim_store);

    // Snapshot exact file bytes of all legacy and interim files before touching HomeStore.
    let interim_db_path = rooms_dir.join("interim-g23").join("inbox.sqlite3");
    let interim_attempt_path = attempts_dir.join("interim-attempt-1");
    let session_pointer_path = sessions_dir.join("legacy-sess-1");

    let legacy_db_before = std::fs::read(&legacy_db_path)?;
    let legacy_wal_before = std::fs::read(legacy_root.join("inbox.sqlite3-wal"))?;
    let interim_db_before = std::fs::read(&interim_db_path)?;
    let interim_wal_before =
        std::fs::read(rooms_dir.join("interim-g23").join("inbox.sqlite3-wal"))?;
    let attempt_ptr_before = std::fs::read(&interim_attempt_path)?;
    let session_ptr_before = std::fs::read(&session_pointer_path)?;
    let rooms_before = list_entries(&rooms_dir)?;
    let attempts_before = list_entries(&attempts_dir)?;
    let sessions_before = list_entries(&sessions_dir)?;

    // 3. Open the per-home store in the SAME Formation home directory and open two new groups.
    let home = HomeStore::create(&home_dir)?;
    let home_g1 = GroupId::try_new("home-g1")?;
    let home_attempt_1 = OpeningAttempt::try_new("home-attempt-1")?;
    let home_attempt_2 = OpeningAttempt::try_new("home-attempt-2")?;

    let g1 = home
        .open_group(&OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &home_attempt_1,
            identity: GroupIdentityRequest::Scribe(&home_g1),
            title: Some("home group one"),
            actor: Some("0-colonel"),
            reason: "open in formation.sqlite3",
            at: 600,
            affected_ids: &["orbit".to_owned()],
            evidence_refs: &[],
        })?
        .into_record();
    let g2 = home
        .open_group(&OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &home_attempt_2,
            identity: GroupIdentityRequest::Local(None),
            title: Some("home group two"),
            actor: Some("0-colonel"),
            reason: "open local in formation.sqlite3",
            at: 610,
            affected_ids: &["canon".to_owned()],
            evidence_refs: &[],
        })?
        .into_record();
    assert_eq!(home.read_strict()?.groups().list()?, vec![g1, g2]);

    // 4. Read both legacy and interim stores through HomeStore's compatibility readers.
    let compat = home.compat_rooms()?;
    assert_eq!(
        compat,
        vec![
            CompatRoomEntry {
                name: "interim-g23".to_owned(),
                format: StoreFormat::VersionedGroup(Box::new(interim_rev2.clone())),
            },
            CompatRoomEntry {
                name: "legacy-shift".to_owned(),
                format: StoreFormat::LegacyRoom {
                    schema_version: 32,
                    closed: Some((450, "0-chief".to_owned())),
                },
            },
        ]
    );

    let legacy_snap = home.compat_room_snapshot("legacy-shift")?;
    assert_eq!(legacy_snap.messages().unread("admiral")?.len(), 1);
    assert_eq!(legacy_snap.closure()?, Some((450, "0-chief".to_owned())));
    drop(legacy_snap);

    let interim_snap = home.compat_room_snapshot("interim-g23")?;
    assert_eq!(interim_snap.group().record()?, Some(interim_rev2));
    assert_eq!(interim_snap.group().history()?.len(), 2);
    drop(interim_snap);

    // 5. Verify every legacy and interim file and directory listing stayed completely unmodified.
    assert_eq!(std::fs::read(&legacy_db_path)?, legacy_db_before);
    assert_eq!(
        std::fs::read(legacy_root.join("inbox.sqlite3-wal"))?,
        legacy_wal_before
    );
    assert_eq!(std::fs::read(&interim_db_path)?, interim_db_before);
    assert_eq!(
        std::fs::read(rooms_dir.join("interim-g23").join("inbox.sqlite3-wal"))?,
        interim_wal_before
    );
    assert_eq!(std::fs::read(&interim_attempt_path)?, attempt_ptr_before);
    assert_eq!(std::fs::read(&session_pointer_path)?, session_ptr_before);
    assert_eq!(list_entries(&rooms_dir)?, rooms_before);
    assert_eq!(list_entries(&attempts_dir)?, attempts_before);
    assert_eq!(list_entries(&sessions_dir)?, sessions_before);

    let verify_legacy = Connection::open(&legacy_db_path)?;
    assert_eq!(
        verify_legacy.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        32
    );
    Ok(())
}
