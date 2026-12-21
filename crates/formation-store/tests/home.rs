//! Exercise the per-home versioned `formation.sqlite3` store and compatibility readers.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up, inspects and verifies fixture files; production code uses cw_fs"
)]

use cw_base::Kind;
use cw_sqlite::rusqlite::Connection;
use formation_store::contract::roster::{Host, Route, Seat as RosterSeatDef, Workspace};
use formation_store::contract::{
    AuditEvent, AuditStatus, CardLine, CloseGroup, CompatRoomEntry, DeliveryState,
    GROUP_FORMAT_VERSION, GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind,
    GroupChangeKind, GroupCloseKind, GroupId, GroupIdOrigin, GroupIdentityRequest, GroupLifecycle,
    GroupLifecycleState, GroupTransition, GroupUpdate, HOME_DB_FILENAME, HOME_FORMAT_VERSION,
    HomeStoreInfo, HookProvider, HouseClass, HouseSubject, NewGrant, NewRule, NewWatch, OpenGroup,
    OpenGroupOutcome, OpeningAttempt, Request, RequestOption, RequestSettlement, RequestState,
    RevokeStatus, RuleLifetime, RuleOrigin, SeatHistoryEvent, StoreFormat, TransferAuthorization,
    TransferKind, TransferRequest, TransferSession, WatchRole, WatchState,
};
use formation_store::{HomeStore, LogQuery, Role, Roster, SessionId, Store};
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use time::OffsetDateTime;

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
            schema_version: 16,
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

fn open_scribe_group(
    home: &HomeStore,
    id_str: &str,
    attempt_str: &str,
    at: i64,
) -> Result<GroupId, Box<dyn std::error::Error>> {
    let id = GroupId::try_new(id_str)?;
    let attempt = OpeningAttempt::try_new(attempt_str)?;
    let _ = home.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Scribe(&id),
        title: Some(id_str),
        actor: Some("0-colonel"),
        reason: "test group open",
        at,
        affected_ids: &[],
        evidence_refs: &[],
    })?;
    Ok(id)
}

fn test_err(message: &'static str) -> cw_base::Error {
    cw_base::Error::new(
        Kind::Internal,
        "test_assert",
        std::io::Error::other(message),
    )
}

fn sample_roster(workspace_repo: &str) -> Roster {
    let mut workspaces = BTreeMap::new();
    workspaces.insert(
        "orbit".to_owned(),
        Workspace {
            selector: Some("ws-orbit".to_owned()),
            repo: Some(workspace_repo.to_owned()),
            base: Some("agent-main".to_owned()),
        },
    );
    Roster {
        version: 2,
        skill: Some("/skills/formation".to_owned()),
        house_rules: Some("/house/rules.toml".to_owned()),
        workspaces,
        seats: vec![
            RosterSeatDef {
                name: "captain".to_owned(),
                role: Role::Captain,
                workspace: Some("orbit".to_owned()),
                workspaces: Some(vec!["orbit".to_owned(), "canon".to_owned()]),
                model: Some("neon".to_owned()),
                effort: Some("high".to_owned()),
                record: Some("plan-1".to_owned()),
                reports_to: Some("0-colonel".to_owned()),
                crew: Some("neon@high".to_owned()),
                host: Host::CodexDesktop,
            },
            RosterSeatDef {
                name: "sergeant".to_owned(),
                role: Role::Sergeant,
                workspace: Some("orbit".to_owned()),
                workspaces: None,
                model: Some("neon".to_owned()),
                effort: Some("medium".to_owned()),
                record: None,
                reports_to: Some("captain".to_owned()),
                crew: None,
                host: Host::CodexDesktop,
            },
        ],
        routes: vec![Route {
            from: "captain".to_owned(),
            to: "sergeant".to_owned(),
        }],
    }
}

fn sample_request(id: &str, ask: &str, holder: &str, at: i64) -> Request {
    let ts = OffsetDateTime::from_unix_timestamp(at).unwrap_or(OffsetDateTime::UNIX_EPOCH);
    Request {
        id: id.to_owned(),
        asker: "sergeant".to_owned(),
        class: "deploy".to_owned(),
        workspace: "orbit".to_owned(),
        binds: vec!["orbit".to_owned()],
        record: "task-shared-1".to_owned(),
        ask: ask.to_owned(),
        options: vec![
            RequestOption {
                label: "a".to_owned(),
                text: "proceed".to_owned(),
            },
            RequestOption {
                label: "b".to_owned(),
                text: "hold".to_owned(),
            },
        ],
        recommendation: "a".to_owned(),
        blocking: true,
        opened_at: ts,
        updated_at: ts,
        state: RequestState::Open {
            holder: Some(holder.to_owned()),
        },
        advice: Vec::new(),
        overturned: Vec::new(),
    }
}

fn sample_audit(command: &str, target: &str, at: i64) -> AuditEvent {
    AuditEvent {
        at: OffsetDateTime::from_unix_timestamp(at).unwrap_or(OffsetDateTime::UNIX_EPOCH),
        actor: Some("tester".to_owned()),
        caller: Some("captain".to_owned()),
        terminal: false,
        command: command.to_owned(),
        inputs: None,
        status: AuditStatus::Success,
        target: Some(target.to_owned()),
        error_code: None,
        duration_ms: 2,
    }
}

#[test]
fn interleave_two_groups_reusing_ids_without_cross_group_leakage()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let alpha = open_scribe_group(&home, "g-alpha", "open-alpha", 100)?;
    let beta = open_scribe_group(&home, "g-beta", "open-beta", 101)?;

    let alpha_cap_sess = SessionId::try_new("sess-alpha-cap")?;
    let alpha_sgt_sess = SessionId::try_new("sess-alpha-sgt")?;
    let beta_cap_sess = SessionId::try_new("sess-beta-cap")?;
    let beta_sgt_sess = SessionId::try_new("sess-beta-sgt")?;

    // Interleave joins, rosters, cards, grants, rules, requests, mail, audit, watches, leases
    // and hook waiters using identical seat, receipt, message, lease, grant, rule and request IDs.
    home.write_group(&alpha, |tx| {
        let cap = tx.seats().bind("captain", Some(&alpha_cap_sess))?;
        assert_eq!(cap.seat.generation, 1);
        let _ = tx.seats().bind("sergeant", Some(&alpha_sgt_sess))?;
        assert!(
            tx.seats()
                .mark_hook(&alpha_cap_sess, HookProvider::Codex, false)?
        );
        assert!(tx.seats().touch("captain", 110)?);

        tx.roster()
            .apply(&sample_roster("repo-alpha"), 110, Some("0-colonel"))?;
        tx.cards().stamp("captain", 111, "0-colonel")?;
        tx.cards().set(
            "captain",
            &CardLine {
                position: 0,
                label: "focus".to_owned(),
                text: "alpha focus".to_owned(),
            },
        )?;

        tx.grants().replace_house_classes(&[HouseClass {
            name: "deploy".to_owned(),
            covers: "alpha deploys".to_owned(),
            holder: "admiral".to_owned(),
            note: None,
        }])?;
        let grant = tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Seat,
            target: "captain",
            class: "deploy",
            workspace: "orbit",
            limit: Some("alpha only"),
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "alpha direction",
            entered_by: Some("admiral"),
            entered_at: 112,
            entered_at_ns: 0,
        })?;
        assert_eq!(grant.id, 1);

        tx.rules().replace_subjects(&[HouseSubject {
            name: "git".to_owned(),
            covers: "alpha git".to_owned(),
        }])?;
        let rule_seq = tx.rules().insert(&NewRule {
            id: "no-force-push",
            rule: "Alpha rule text",
            to: &["all".to_owned()],
            workspaces: &["orbit".to_owned()],
            about: &["git".to_owned()],
            source: "alpha house",
            supersedes: &[],
            instead_of: &[],
            beside: &[],
            enforced_by: None,
            lifetime: RuleLifetime::Standing,
            origin: RuleOrigin::House,
            entered_by: Some("admiral"),
            entered_at: 113,
            entered_at_ns: 0,
        })?;
        assert_eq!(rule_seq, 1);

        tx.requests()
            .insert(&sample_request("req-1", "Alpha deploy?", "captain", 114))?;
        let r1 = tx
            .messages()
            .insert("sergeant", "captain", "msg-1", "alpha body 1", 115)?;
        assert_eq!(r1, 1);
        tx.messages().mark_request(r1, "req-1")?;
        let r2 = tx
            .messages()
            .insert("captain", "sergeant", "msg-2", "alpha reply", 116)?;
        assert_eq!(r2, 2);
        tx.messages().mark_reply(r2, r1)?;

        assert_eq!(
            tx.audit()
                .append(&sample_audit("mail join", "captain", 117))?,
            1
        );

        assert!(!tx.watch().put(&NewWatch {
            recipient: "captain",
            name: "ci",
            command: "echo alpha",
            cwd: "/alpha",
            every: 60,
            added_by: "captain",
            added_at: 118,
        })?);
        assert!(tx.watch().mark_handed("captain", "ci", "fp-1", 118)?);
        assert!(
            tx.watch()
                .record_failure("captain", "ci", "alpha fail", 118)?
        );
        let (lease_id, role) = tx.watch_reader().register("captain", 1001, 118, 200)?;
        assert_eq!(lease_id, 1);
        assert!(matches!(role, WatchRole::Reader));

        let token = tx
            .hook_waiter()
            .claim("captain", &alpha_cap_sess, 1001, 118, 200)?;
        assert_eq!(token, Some(1));
        Ok(())
    })?;

    // Now write the exact same IDs into g-beta with distinct payloads.
    home.write_group(&beta, |tx| {
        let cap = tx.seats().bind("captain", Some(&beta_cap_sess))?;
        assert_eq!(cap.seat.generation, 1);
        let _ = tx.seats().bind("sergeant", Some(&beta_sgt_sess))?;
        assert!(
            tx.seats()
                .mark_hook(&beta_cap_sess, HookProvider::Claude, true)?
        );
        assert!(tx.seats().touch("captain", 210)?);

        tx.roster()
            .apply(&sample_roster("repo-beta"), 210, Some("0-colonel"))?;
        tx.cards().stamp("captain", 211, "0-colonel")?;
        tx.cards().set(
            "captain",
            &CardLine {
                position: 0,
                label: "focus".to_owned(),
                text: "beta focus".to_owned(),
            },
        )?;

        tx.grants().replace_house_classes(&[HouseClass {
            name: "deploy".to_owned(),
            covers: "beta deploys".to_owned(),
            holder: "admiral".to_owned(),
            note: None,
        }])?;
        let grant = tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Seat,
            target: "captain",
            class: "deploy",
            workspace: "orbit",
            limit: Some("beta only"),
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "beta direction",
            entered_by: Some("admiral"),
            entered_at: 212,
            entered_at_ns: 0,
        })?;
        assert_eq!(grant.id, 1);

        tx.rules().replace_subjects(&[HouseSubject {
            name: "git".to_owned(),
            covers: "beta git".to_owned(),
        }])?;
        let rule_seq = tx.rules().insert(&NewRule {
            id: "no-force-push",
            rule: "Beta rule text",
            to: &["all".to_owned()],
            workspaces: &["orbit".to_owned()],
            about: &["git".to_owned()],
            source: "beta house",
            supersedes: &[],
            instead_of: &[],
            beside: &[],
            enforced_by: None,
            lifetime: RuleLifetime::Standing,
            origin: RuleOrigin::House,
            entered_by: Some("admiral"),
            entered_at: 213,
            entered_at_ns: 0,
        })?;
        assert_eq!(rule_seq, 1);

        tx.requests()
            .insert(&sample_request("req-1", "Beta deploy?", "captain", 214))?;
        let r1 = tx
            .messages()
            .insert("sergeant", "captain", "msg-1", "beta body 1", 215)?;
        assert_eq!(r1, 1);
        tx.messages().mark_request(r1, "req-1")?;
        let r2 = tx
            .messages()
            .insert("captain", "sergeant", "msg-2", "beta reply", 216)?;
        assert_eq!(r2, 2);
        tx.messages().mark_reply(r2, r1)?;

        assert_eq!(
            tx.audit()
                .append(&sample_audit("mail join", "captain", 217))?,
            1
        );

        assert!(!tx.watch().put(&NewWatch {
            recipient: "captain",
            name: "ci",
            command: "echo beta",
            cwd: "/beta",
            every: 90,
            added_by: "captain",
            added_at: 218,
        })?);
        assert!(tx.watch().mark_handed("captain", "ci", "fp-1", 218)?);
        assert!(
            tx.watch()
                .record_failure("captain", "ci", "beta fail", 218)?
        );
        let (lease_id, role) = tx.watch_reader().register("captain", 2002, 218, 300)?;
        assert_eq!(lease_id, 1);
        assert!(matches!(role, WatchRole::Reader));

        let token = tx
            .hook_waiter()
            .claim("captain", &beta_cap_sess, 2002, 218, 300)?;
        assert_eq!(token, Some(1));
        Ok(())
    })?;

    // Mutate g-alpha heavily (retries, deliver, ack, grant revoke, rule replace, request settle,
    // watch stop/remove, hook waiter release) and verify g-beta is 100% untouched.
    home.write_group(&alpha, |tx| {
        // Replay lookup sees only g-alpha's original send.
        let prior = tx
            .messages()
            .prior_delivery("sergeant", "msg-1")?
            .ok_or_else(|| test_err("expected alpha prior delivery"))?;
        assert_eq!(prior.receipt, 1);
        assert_eq!(prior.body, "alpha body 1");

        // Hook delivery and ack in g-alpha.
        assert!(tx.messages().deliver(1, 130)?);
        assert!(tx.messages().ack("captain", 1)?);
        assert!(tx.messages().ack("sergeant", 2)?);

        // Revoke grant 1 in g-alpha.
        assert!(matches!(
            tx.grants().revoke(1, Some("admiral"), 131)?,
            RevokeStatus::Revoked(_)
        ));
        // Retire house rule in g-alpha.
        assert_eq!(
            tx.rules().replace_house_rules(&[], Some("admiral"), 132)?,
            1
        );

        // Settle req-1 in g-alpha.
        let mut req = tx
            .requests()
            .get("req-1")?
            .ok_or_else(|| test_err("expected alpha req-1"))?;
        req.state = RequestState::Settled(RequestSettlement {
            option: "a".to_owned(),
            seat: "captain".to_owned(),
            grant_id: Some(1),
            limit: Some("alpha only".to_owned()),
            workspaces: Vec::new(),
            note: Some("settled in alpha".to_owned()),
            source: None,
            entered_by: None,
            terminal: false,
            at: OffsetDateTime::from_unix_timestamp(133).unwrap_or(OffsetDateTime::UNIX_EPOCH),
        });
        req.updated_at =
            OffsetDateTime::from_unix_timestamp(133).unwrap_or(OffsetDateTime::UNIX_EPOCH);
        tx.requests().update(&req)?;

        // Stop watch reader, remove watch and release hook waiter in g-alpha.
        tx.watch_reader().stop(134)?;
        assert_eq!(tx.watch().remove("captain", "ci")?, Some(1));
        assert!(tx.hook_waiter().release("captain", 1)?);
        tx.cards().remove("captain", "focus")?;
        Ok(())
    })?;

    // Inspect committed snapshots of both groups: zero cross-group leakage.
    let snap = home.read_strict()?;
    let alpha_snap = snap.group(&alpha)?;
    let beta_snap = snap.group(&beta)?;

    assert!(alpha_snap.messages().unread("captain")?.is_empty());
    assert!(alpha_snap.grants().active()?.is_empty());
    assert!(alpha_snap.rules().active()?.is_empty());
    assert_eq!(alpha_snap.rules().retired()?.len(), 1);
    assert_eq!(
        alpha_snap
            .requests()
            .standing_rulings("task-shared-1")?
            .len(),
        1
    );
    assert!(alpha_snap.watch().list()?.is_empty());
    assert!(!alpha_snap.watch().holds_lease(1, 150)?);
    assert!(
        !alpha_snap
            .hook_waiter()
            .holds_lease("captain", 1, &alpha_cap_sess, 150)?
    );
    assert_eq!(
        alpha_snap
            .cards()
            .get("captain")?
            .map(|card| card.lines.len()),
        Some(0)
    );

    // Every record in g-beta must remain completely intact with its own values.
    let beta_unread = beta_snap.messages().unread("captain")?;
    assert_eq!(beta_unread.len(), 1);
    assert_eq!(beta_unread[0].receipt, 1);
    assert_eq!(beta_unread[0].body, "beta body 1");
    assert_eq!(beta_unread[0].request_id.as_deref(), Some("req-1"));
    let beta_log = beta_snap.messages().log(&LogQuery {
        caller: None,
        seat: None,
        with: None,
        since: None,
        no_watch: false,
        limit: 10,
        receipts: None,
    })?;
    assert_eq!(beta_log.len(), 2);
    assert!(matches!(beta_log[0].state, DeliveryState::Stored));
    assert_eq!(beta_snap.messages().thread_links()?.len(), 2);

    let beta_grants = beta_snap.grants().active()?;
    assert_eq!(beta_grants.len(), 1);
    assert_eq!(beta_grants[0].id, 1);
    assert_eq!(beta_grants[0].limit.as_deref(), Some("beta only"));
    assert_eq!(
        beta_snap.grants().house_classes()?[0].covers,
        "beta deploys"
    );

    let beta_rules = beta_snap.rules().active()?;
    assert_eq!(beta_rules.len(), 1);
    assert_eq!(beta_rules[0].rule, "Beta rule text");
    assert!(beta_snap.rules().retired()?.is_empty());
    assert_eq!(beta_snap.rules().subjects()?[0].covers, "beta git");

    let beta_req = beta_snap
        .requests()
        .get("req-1")?
        .ok_or("beta req-1 must still exist")?;
    assert_eq!(beta_req.ask, "Beta deploy?");
    assert!(matches!(beta_req.state, RequestState::Open { .. }));
    assert!(
        beta_snap
            .requests()
            .standing_rulings("task-shared-1")?
            .is_empty()
    );

    let beta_watches = beta_snap.watch().list()?;
    assert_eq!(beta_watches.len(), 1);
    assert_eq!(beta_watches[0].command, "echo beta");
    assert_eq!(beta_watches[0].remembered, 1);
    assert!(beta_snap.watch().holds_lease(1, 250)?);
    assert!(
        beta_snap
            .hook_waiter()
            .holds_lease("captain", 1, &beta_cap_sess, 250)?
    );
    assert!(
        !beta_snap
            .hook_waiter()
            .holds_lease("captain", 1, &alpha_cap_sess, 250)?
    );
    assert_eq!(
        beta_snap
            .cards()
            .get("captain")?
            .and_then(|card| card.lines.into_iter().next())
            .map(|line| line.text),
        Some("beta focus".to_owned())
    );
    let beta_roster = beta_snap.roster().seats()?;
    assert_eq!(
        beta_snap
            .roster()
            .card_context(&beta_roster[0])?
            .workspace
            .and_then(|workspace| workspace.repo),
        Some("repo-beta".to_owned())
    );
    assert_eq!(beta_snap.audit().list()?.len(), 1);
    assert_ne!(alpha_snap.first_join()?, beta_snap.first_join()?);
    assert_eq!(beta_snap.seats().by_session(&alpha_cap_sess)?, None);
    assert_eq!(
        beta_snap.seats().by_session(&beta_cap_sess)?.as_deref(),
        Some("captain")
    );
    drop(snap);

    // Closing g-alpha releases its sessions and refuses subsequent writes while g-beta stays live.
    home.write(|tx| {
        tx.groups().close(
            &alpha,
            &CloseGroup {
                expected_revision: 1,
                kind: GroupCloseKind::Verified,
                actor: Some("0-colonel"),
                reason: "alpha done",
                successors: &[],
                at: 260,
                affected_ids: &[],
                evidence_refs: &[],
            },
        )
    })?;
    let closed_write_err = home
        .write_group(&alpha, |tx| {
            tx.messages()
                .insert("captain", "sergeant", "late", "no", 261)
        })
        .err()
        .ok_or("writing to a closed group must fail")?;
    assert_eq!(closed_write_err.kind(), Kind::Refused);
    assert_eq!(closed_write_err.code(), "group_state");

    let after_close = home.read_strict()?;
    assert_eq!(after_close.session_route(&alpha_cap_sess)?, None);
    assert_eq!(
        after_close
            .session_route(&beta_cap_sess)?
            .map(|seat| (seat.group_id, seat.name)),
        Some((beta.clone(), "captain".to_owned()))
    );
    assert!(after_close.group(&beta)?.watch().holds_lease(1, 265)?);
    Ok(())
}

#[test]
fn constraints_and_multi_table_transaction_rollback_leave_zero_partial_state()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let alpha = open_scribe_group(&home, "g-alpha", "open-alpha", 100)?;
    let beta = open_scribe_group(&home, "g-beta", "open-beta", 101)?;
    let sess_a = SessionId::try_new("sess-a")?;
    let sess_b = SessionId::try_new("sess-b")?;

    // Seed baseline state in g-beta (receipt 1 and req-beta-only).
    home.write_group(&beta, |tx| {
        let _ = tx.seats().bind("captain", Some(&sess_b))?;
        tx.requests().insert(&sample_request(
            "req-beta-only",
            "Beta only",
            "captain",
            110,
        ))?;
        let r1 = tx
            .messages()
            .insert("sergeant", "captain", "beta-1", "beta msg", 110)?;
        assert_eq!(r1, 1);
        Ok(())
    })?;

    // 1. Multi-table rollback on application refusal: mutate every table then fail.
    let abort_err = home.write_group(&alpha, |tx| {
        let _ = tx.seats().bind("captain", Some(&sess_a))?;
        tx.roster()
            .apply(&sample_roster("repo-alpha"), 120, Some("0-colonel"))?;
        tx.cards().stamp("captain", 120, "0-colonel")?;
        let _ = tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Seat,
            target: "captain",
            class: "deploy",
            workspace: "orbit",
            limit: None,
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "rolled back",
            entered_by: Some("admiral"),
            entered_at: 120,
            entered_at_ns: 0,
        })?;
        tx.requests()
            .insert(&sample_request("req-rb", "Roll back", "captain", 120))?;
        let _ = tx
            .messages()
            .insert("sergeant", "captain", "msg-rb", "rolled back", 120)?;
        let _ = tx
            .audit()
            .append(&sample_audit("mail send", "captain", 120))?;
        let _ = tx.watch().put(&NewWatch {
            recipient: "captain",
            name: "ci",
            command: "true",
            cwd: "/",
            every: 60,
            added_by: "captain",
            added_at: 120,
        })?;
        let _ = tx.watch_reader().register("captain", 10, 120, 200)?;
        let _ = tx.hook_waiter().claim("captain", &sess_a, 10, 120, 200)?;
        Err::<(), cw_base::Error>(cw_base::Error::new(
            Kind::Refused,
            "simulated_abort",
            std::io::Error::other("abort multi-table tx"),
        ))
    });
    assert!(abort_err.is_err());

    let snap = home.read_strict()?;
    let alpha_group = snap.group(&alpha)?;
    assert!(alpha_group.seats().list()?.is_empty());
    assert!(alpha_group.roster().seats()?.is_empty());
    assert!(alpha_group.cards().get("captain")?.is_none());
    assert!(alpha_group.grants().active()?.is_empty());
    assert!(alpha_group.requests().list()?.is_empty());
    assert!(alpha_group.messages().unread("captain")?.is_empty());
    assert!(alpha_group.audit().list()?.is_empty());
    assert!(alpha_group.watch().list()?.is_empty());
    assert!(alpha_group.watch().readers(125)?.reader.is_none());
    assert!(
        !alpha_group
            .hook_waiter()
            .holds_lease("captain", 1, &sess_a, 125)?
    );
    drop(snap);

    // Next write after rollback allocates receipt 1 and grant 1 (sequences rolled back too).
    home.write_group(&alpha, |tx| {
        assert_eq!(tx.messages().next_receipt()?, 1);
        let r1 = tx
            .messages()
            .insert("sergeant", "captain", "msg-1", "first", 130)?;
        assert_eq!(r1, 1);
        Ok(())
    })?;

    // 2. Duplicate (group_id, sender, id) fails UNIQUE constraint and rolls back prior inserts.
    let dup_msg = home.write_group(&alpha, |tx| {
        let _ = tx.seats().bind("ghost", None)?;
        let _ = tx
            .messages()
            .insert("sergeant", "captain", "msg-1", "duplicate", 131)?;
        Ok(())
    });
    assert!(dup_msg.is_err());
    assert!(
        !home
            .read_strict()?
            .group(&alpha)?
            .seats()
            .contains("ghost")?
    );

    // 3. Cross-group reply_to violates composite FOREIGN KEY (group_id, reply_to).
    let bad_reply = home.write_group(&alpha, |tx| {
        let r2 = tx
            .messages()
            .insert("captain", "sergeant", "msg-reply", "bad fk", 132)?;
        tx.messages().mark_reply(r2, 999)
    });
    assert!(bad_reply.is_err());
    assert_eq!(
        home.read_strict()?
            .group(&alpha)?
            .messages()
            .sent("captain", 10)?
            .0,
        0
    );

    // 4. Cross-group mark_request cannot reference a request that only exists in g-beta.
    let cross_req = home
        .write_group(&alpha, |tx| {
            let r2 = tx
                .messages()
                .insert("captain", "sergeant", "msg-req", "cross req", 133)?;
            tx.messages().mark_request(r2, "req-beta-only")
        })
        .err()
        .ok_or("cross-group mark_request must fail")?;
    assert_eq!(cross_req.kind(), Kind::NotFound);
    assert_eq!(cross_req.code(), "request_not_found");
    assert_eq!(
        home.read_strict()?
            .group(&alpha)?
            .messages()
            .sent("captain", 10)?
            .0,
        0
    );

    // 5. Single-group bind refuses stealing a session held by g-beta.
    let steal_err = home
        .write_group(&alpha, |tx| tx.seats().bind("captain", Some(&sess_b)))
        .err()
        .ok_or("single-group bind must refuse stealing a session from another group")?;
    assert_eq!(steal_err.kind(), Kind::Refused);
    assert_eq!(steal_err.code(), "cross_group_conflict");
    assert_eq!(
        home.read_strict()?
            .session_route(&sess_b)?
            .map(|seat| seat.group_id),
        Some(beta.clone())
    );

    // 6. Duplicate active rule id and invalid watch interval fail SQLite constraints and roll back.
    let dup_rule = home.write_group(&alpha, |tx| {
        let rule = NewRule {
            id: "dup-rule",
            rule: "Rule one",
            to: &["all".to_owned()],
            workspaces: &["all".to_owned()],
            about: &["git".to_owned()],
            source: "house",
            supersedes: &[],
            instead_of: &[],
            beside: &[],
            enforced_by: None,
            lifetime: RuleLifetime::Day,
            origin: RuleOrigin::Day,
            entered_by: Some("admiral"),
            entered_at: 134,
            entered_at_ns: 0,
        };
        let _ = tx.rules().insert(&rule)?;
        let _ = tx.rules().insert(&rule)?;
        Ok(())
    });
    assert!(dup_rule.is_err());
    assert!(
        home.read_strict()?
            .group(&alpha)?
            .rules()
            .active()?
            .is_empty()
    );

    let bad_watch = home.write_group(&alpha, |tx| {
        tx.watch().put(&NewWatch {
            recipient: "captain",
            name: "too-fast",
            command: "true",
            cwd: "/",
            every: 5,
            added_by: "captain",
            added_at: 135,
        })
    });
    assert!(bad_watch.is_err());

    // 7. Suspended group refuses new roster assignments while preserving existing state.
    home.write(|tx| {
        tx.groups().suspend(
            &alpha,
            &GroupTransition {
                expected_revision: 1,
                actor: Some("general"),
                reason: "pause assignments",
                at: 140,
                affected_ids: &[],
                evidence_refs: &[],
            },
        )
    })?;
    let suspended_apply = home
        .write_group(&alpha, |tx| {
            tx.roster()
                .apply(&sample_roster("repo-alpha"), 141, Some("0-colonel"))
        })
        .err()
        .ok_or("suspended group must refuse roster apply")?;
    assert_eq!(suspended_apply.kind(), Kind::Refused);
    assert_eq!(suspended_apply.code(), "group_state");

    // 8. Raw SQLite FK enforcement rejects orphan group_id and cross-group waiter references.
    let conn = Connection::open(home.db_path())?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    assert!(
        conn.execute(
            "INSERT INTO group_seat (group_id, name, generation, seen)
             VALUES ('g-nonexistent', 'captain', 1, 0)",
            [],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO group_hook_waiter
                (group_id, seat, token, generation, session_id, pid, heartbeat, expires_at)
             VALUES ('g-alpha', 'captain', 1, 1, 'sess-b', 1, 100, 200)",
            [],
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn stale_generation_rejection_and_explicit_cross_group_transfer_boundaries()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let alpha = open_scribe_group(&home, "g-alpha", "open-alpha", 100)?;
    let beta = open_scribe_group(&home, "g-beta", "open-beta", 101)?;

    let sess_1 = SessionId::try_new("sess-occupant-1")?;
    let sess_2 = SessionId::try_new("sess-occupant-2")?;

    // Generation 1 join, idempotent re-join, waiter claim, then replacement -> generation 2,
    // then ABA rebind back to sess_1 -> generation 3.
    home.write_group(&alpha, |tx| {
        let first = tx.seats().bind("captain", Some(&sess_1))?;
        assert_eq!(first.seat.generation, 1);
        assert_eq!(first.replaced_session, None);

        let token1 = tx
            .hook_waiter()
            .claim_for_generation("captain", 1, &sess_1, 10, 110, 200)?;
        assert_eq!(token1, Some(1));

        // Idempotent re-join keeps generation 1 and live waiter token 1.
        let retry = tx.seats().bind("captain", Some(&sess_1))?;
        assert_eq!(retry.seat.generation, 1);
        assert!(
            tx.hook_waiter()
                .holds_lease_for_generation("captain", 1, 1, &sess_1, 120)?
        );

        let r1 = tx
            .messages()
            .insert("sergeant", "captain", "m-gen", "check generation", 120)?;
        assert_eq!(r1, 1);

        // Replacement advances generation 1 -> 2 and fences token 1 immediately.
        let replaced = tx.seats().bind_if_generation("captain", 1, Some(&sess_2))?;
        assert_eq!(replaced.seat.generation, 2);
        assert_eq!(
            replaced.replaced_session.as_deref(),
            Some("sess-occupant-1")
        );
        assert!(
            !tx.hook_waiter()
                .holds_lease_for_generation("captain", 1, 1, &sess_1, 125)?
        );
        assert!(
            !tx.hook_waiter()
                .renew_for_generation("captain", 1, 1, &sess_1, 125, 250)?
        );

        // Stale generation 1 is rejected across seat, hook, wake, ack and waiter writes.
        let stale_bind = tx
            .seats()
            .bind_if_generation("captain", 1, Some(&sess_1))
            .err()
            .ok_or_else(|| test_err("stale bind_if_generation must fail"))?;
        assert_eq!(stale_bind.code(), "stale_seat_generation");

        let stale_touch = tx
            .seats()
            .touch_for_generation("captain", 1, 126)
            .err()
            .ok_or_else(|| test_err("stale touch_for_generation must fail"))?;
        assert_eq!(stale_touch.code(), "stale_seat_generation");

        let stale_hook = tx
            .seats()
            .mark_hook_for_generation("captain", 1, &sess_1, HookProvider::Codex, false)
            .err()
            .ok_or_else(|| test_err("stale mark_hook_for_generation must fail"))?;
        assert_eq!(stale_hook.code(), "stale_seat_generation");

        let stale_wake = tx
            .seats()
            .claim_codex_wake_for_generation("captain", 1, &sess_1)
            .err()
            .ok_or_else(|| test_err("stale claim_codex_wake_for_generation must fail"))?;
        assert_eq!(stale_wake.code(), "stale_seat_generation");

        let stale_ack = tx
            .messages()
            .ack_for_generation("captain", 1, r1)
            .err()
            .ok_or_else(|| test_err("stale ack_for_generation must fail"))?;
        assert_eq!(stale_ack.code(), "stale_seat_generation");

        let stale_claim = tx
            .hook_waiter()
            .claim_for_generation("captain", 1, &sess_1, 11, 126, 250)
            .err()
            .ok_or_else(|| test_err("stale claim_for_generation must fail"))?;
        assert_eq!(stale_claim.code(), "stale_seat_generation");

        // ABA: rebinding back to sess_1 advances generation 2 -> 3; gen 1 stays permanently fenced.
        let aba = tx.seats().bind_if_generation("captain", 2, Some(&sess_1))?;
        assert_eq!(aba.seat.generation, 3);
        assert!(
            !tx.hook_waiter()
                .holds_lease_for_generation("captain", 1, 1, &sess_1, 130)?
        );
        assert_eq!(
            tx.seats()
                .verify_occupant("captain", 1, &sess_1)
                .err()
                .map(|err| err.code().to_owned()),
            Some("stale_seat_generation".to_owned())
        );

        // Current generation 3 succeeds cleanly.
        assert!(tx.messages().ack_for_generation("captain", 3, r1)?);
        tx.seats()
            .mark_hook_for_generation("captain", 3, &sess_1, HookProvider::Codex, false)?;
        assert!(
            tx.seats()
                .claim_codex_wake_for_generation("captain", 3, &sess_1)?
        );
        Ok(())
    })?;

    // Retire an independent seat and verify retired seats reject reuse and stale retire calls.
    home.write_group(&alpha, |tx| {
        let sgt = tx.seats().bind("sergeant", Some(&sess_2))?;
        assert_eq!(sgt.seat.generation, 1);
        let stale_retire = tx
            .seats()
            .retire("sergeant", 9, 140)
            .err()
            .ok_or_else(|| test_err("stale retire must fail"))?;
        assert_eq!(stale_retire.code(), "stale_seat_generation");

        let retired = tx.seats().retire("sergeant", 1, 140)?;
        assert_eq!(retired.generation, 2);
        assert_eq!(retired.session_id, None);
        assert_eq!(retired.retired_at, Some(140));

        let reuse_err = tx
            .seats()
            .bind("sergeant", Some(&sess_2))
            .err()
            .ok_or_else(|| test_err("reusing a retired seat must fail"))?;
        assert_eq!(reuse_err.kind(), Kind::Refused);
        assert_eq!(reuse_err.code(), "seat_retired");
        Ok(())
    })?;

    // Seed delegated grants & rosters in alpha and beta to test explicit cross-group transfers.
    let (alpha_grant_id, beta_grant_id) = home.write(|tx| {
        let g_a = tx.group(&alpha)?;
        let g_b = tx.group(&beta)?;
        g_a.roster()
            .apply(&sample_roster("repo-alpha"), 150, Some("0-colonel"))?;
        g_b.roster()
            .apply(&sample_roster("repo-beta"), 150, Some("0-colonel"))?;
        let alpha_grant = g_a.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Seat,
            target: "captain",
            class: "transfer",
            workspace: "all",
            limit: None,
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "alpha transfer grant",
            entered_by: Some("admiral"),
            entered_at: 150,
            entered_at_ns: 0,
        })?;
        // Grant by rank in beta (captain holds Role::Captain in beta's roster).
        let beta_grant = g_b.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Rank,
            target: "captain",
            class: "transfer",
            workspace: "all",
            limit: None,
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "beta transfer grant",
            entered_by: Some("admiral"),
            entered_at: 150,
            entered_at_ns: 0,
        })?;
        g_a.requests()
            .insert(&sample_request("req-move", "Move me", "captain", 150))?;
        Ok((alpha_grant.id, beta_grant.id))
    })?;

    // Refused transfer cases: self-transfer, stale source generation, missing/withheld grant.
    let self_transfer = home
        .write(|tx| {
            tx.transfer().transfer_session(&TransferSession {
                source_group: &alpha,
                source_seat: "captain",
                expected_source_generation: 3,
                destination_group: &alpha,
                destination_seat: "other",
                expected_destination_generation: None,
                session: &sess_1,
                authorization: TransferAuthorization::Operator {
                    actor: "admiral",
                    source: "direct order",
                },
                reason: "invalid same group",
                at: 155,
            })
        })
        .err()
        .ok_or("same-group transfer must fail")?;
    assert_eq!(self_transfer.kind(), Kind::Usage);
    assert_eq!(self_transfer.code(), "invalid_transfer");

    let stale_transfer = home
        .write(|tx| {
            tx.transfer().transfer_session(&TransferSession {
                source_group: &alpha,
                source_seat: "captain",
                expected_source_generation: 2,
                destination_group: &beta,
                destination_seat: "captain",
                expected_destination_generation: None,
                session: &sess_1,
                authorization: TransferAuthorization::Delegated {
                    actor: "captain",
                    source_grant_id: alpha_grant_id,
                    destination_grant_id: beta_grant_id,
                },
                reason: "stale source gen",
                at: 156,
            })
        })
        .err()
        .ok_or("stale source generation transfer must fail")?;
    assert_eq!(stale_transfer.code(), "stale_seat_generation");

    // Retired actor in source is refused even before seat-target matching.
    let wrong_actor = home
        .write(|tx| {
            tx.transfer().transfer_session(&TransferSession {
                source_group: &alpha,
                source_seat: "captain",
                expected_source_generation: 3,
                destination_group: &beta,
                destination_seat: "captain",
                expected_destination_generation: None,
                session: &sess_1,
                authorization: TransferAuthorization::Delegated {
                    actor: "sergeant",
                    source_grant_id: alpha_grant_id,
                    destination_grant_id: beta_grant_id,
                },
                reason: "unauthorized actor",
                at: 157,
            })
        })
        .err()
        .ok_or("unauthorized delegated actor must fail")?;
    assert_eq!(wrong_actor.kind(), Kind::Refused);
    assert_eq!(wrong_actor.code(), "transfer_unauthorized");
    let wrong_actor_msg = wrong_actor.to_string();
    for part in [
        format!("acting seat `sergeant` in source group `{alpha}` is retired"),
        format!("grant #{alpha_grant_id}"),
        "class `transfer`".to_owned(),
        "workspace(s) `orbit`, `canon`".to_owned(),
    ] {
        assert!(
            wrong_actor_msg.contains(&part),
            "wrong_actor: expected {part:?} in {wrong_actor_msg:?}"
        );
    }

    // Active withhold in destination overrides the destination grant.
    let withhold_id = home.write_group(&beta, |tx| {
        Ok(tx
            .grants()
            .insert(&NewGrant {
                effect: GrantEffect::Withhold,
                target_kind: GrantTargetKind::Rank,
                target: "captain",
                class: "transfer",
                workspace: "all",
                limit: None,
                lifetime: GrantLifetime::Day,
                origin: GrantOrigin::Room,
                source: "temporary withhold",
                entered_by: Some("admiral"),
                entered_at: 158,
                entered_at_ns: 0,
            })?
            .id)
    })?;
    let withheld_err = home
        .write(|tx| {
            tx.transfer().transfer_session(&TransferSession {
                source_group: &alpha,
                source_seat: "captain",
                expected_source_generation: 3,
                destination_group: &beta,
                destination_seat: "captain",
                expected_destination_generation: None,
                session: &sess_1,
                authorization: TransferAuthorization::Delegated {
                    actor: "captain",
                    source_grant_id: alpha_grant_id,
                    destination_grant_id: beta_grant_id,
                },
                reason: "blocked by withhold",
                at: 159,
            })
        })
        .err()
        .ok_or("withheld destination grant must block transfer")?;
    assert_eq!(withheld_err.code(), "transfer_unauthorized");
    let withheld_msg = withheld_err.to_string();
    for part in [
        "acting seat `captain`".to_owned(),
        format!("destination group `{beta}`"),
        "class `transfer` workspace `all`".to_owned(),
        format!("grant #{beta_grant_id}"),
        "required workspace(s) `orbit`, `canon`".to_owned(),
    ] {
        assert!(
            withheld_msg.contains(&part),
            "withheld_err: expected {part:?} in {withheld_msg:?}"
        );
    }

    // Revoke the withhold; now delegated cross-group session transfer succeeds atomically.
    home.write_group(&beta, |tx| {
        let _ = tx.grants().revoke(withhold_id, Some("admiral"), 160)?;
        Ok(())
    })?;
    let outcome = home.write(|tx| {
        tx.transfer().transfer_session(&TransferSession {
            source_group: &alpha,
            source_seat: "captain",
            expected_source_generation: 3,
            destination_group: &beta,
            destination_seat: "captain",
            expected_destination_generation: None,
            session: &sess_1,
            authorization: TransferAuthorization::Delegated {
                actor: "captain",
                source_grant_id: alpha_grant_id,
                destination_grant_id: beta_grant_id,
            },
            reason: "reassigned platoon captain",
            at: 161,
        })
    })?;
    assert_eq!(outcome.source.generation, 4);
    assert_eq!(outcome.source.session_id, None);
    assert_eq!(outcome.destination.group_id, beta);
    assert_eq!(outcome.destination.generation, 1);
    assert_eq!(outcome.destination.session_id.as_ref(), Some(&sess_1));
    assert_eq!(outcome.transfer.kind, TransferKind::Session);
    assert_eq!(outcome.transfer.source_grant_id, Some(alpha_grant_id));
    assert_eq!(outcome.transfer.destination_grant_id, Some(beta_grant_id));

    // Explicit cross-group request transfer moves the open request with an explicit new holder.
    let req_transfer = home.write(|tx| {
        tx.transfer().transfer_request(&TransferRequest {
            source_group: &alpha,
            destination_group: &beta,
            request_id: "req-move",
            destination_holder: Some("0-colonel"),
            authorization: TransferAuthorization::Operator {
                actor: "admiral",
                source: "operator reassignment",
            },
            reason: "carry open decision to beta",
            at: 162,
        })
    })?;
    assert_eq!(req_transfer.kind, TransferKind::Request);
    assert_eq!(req_transfer.subject, "req-move");

    let snap = home.read_strict()?;
    assert_eq!(
        snap.session_route(&sess_1)?
            .map(|seat| (seat.group_id, seat.name, seat.generation)),
        Some((beta.clone(), "captain".to_owned(), 1))
    );
    assert!(snap.group(&alpha)?.requests().get("req-move")?.is_none());
    let moved_req = snap
        .group(&beta)?
        .requests()
        .get("req-move")?
        .ok_or("moved request should exist in beta")?;
    assert!(matches!(
        moved_req.state,
        RequestState::Open {
            holder: Some(ref holder)
        } if holder == "0-colonel"
    ));
    assert_eq!(snap.transfers().list()?.len(), 2);
    assert_eq!(snap.transfers().for_group(&alpha)?.len(), 2);
    assert_eq!(snap.transfers().for_group(&beta)?.len(), 2);
    Ok(())
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "delegated-transfer cases share one store setup and persisted-state checks"
)]
fn delegated_transfer_enforces_class_workspace_roster_withholds_and_active_actor()
-> Result<(), Box<dyn std::error::Error>> {
    fn seat_def(name: &str, role: Role, primary: Option<&str>, extra: &[&str]) -> RosterSeatDef {
        RosterSeatDef {
            name: name.to_owned(),
            role,
            workspace: primary.map(str::to_owned),
            workspaces: (!extra.is_empty())
                .then(|| extra.iter().map(|ws| (*ws).to_owned()).collect()),
            model: Some("neon".to_owned()),
            effort: Some("high".to_owned()),
            record: None,
            reports_to: None,
            crew: None,
            host: Host::CodexDesktop,
        }
    }

    fn roster_with(seats: Vec<RosterSeatDef>) -> Roster {
        Roster {
            version: 2,
            skill: None,
            house_rules: None,
            workspaces: BTreeMap::new(),
            seats,
            routes: Vec::new(),
        }
    }

    fn insert_entry(
        home: &HomeStore,
        group: &GroupId,
        effect: GrantEffect,
        target: &str,
        class: &str,
        workspace: &str,
        at: i64,
    ) -> Result<i64, Box<dyn std::error::Error>> {
        Ok(home.write_group(group, |tx| {
            Ok(tx
                .grants()
                .insert(&NewGrant {
                    effect,
                    target_kind: GrantTargetKind::Seat,
                    target,
                    class,
                    workspace,
                    limit: None,
                    lifetime: GrantLifetime::Day,
                    origin: GrantOrigin::Room,
                    source: "delegated transfer regression test",
                    entered_by: Some("admiral"),
                    entered_at: at,
                    entered_at_ns: 0,
                })?
                .id)
        })?)
    }

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let alpha = open_scribe_group(&home, "g-alpha", "open-alpha", 100)?;
    let beta = open_scribe_group(&home, "g-beta", "open-beta", 101)?;
    let sess_multi = SessionId::try_new("sess-multi")?;
    let sess_single = SessionId::try_new("sess-single")?;
    let sess_unscoped = SessionId::try_new("sess-unscoped")?;
    let sess_ghost = SessionId::try_new("sess-ghost")?;

    home.write(|tx| {
        let g_a = tx.group(&alpha)?;
        let g_b = tx.group(&beta)?;
        g_a.roster().apply(
            &roster_with(vec![
                seat_def("mover", Role::Captain, Some("orbit"), &["orbit", "canon"]),
                seat_def("single", Role::Captain, Some("orbit"), &[]),
                seat_def("unscoped", Role::Sergeant, None, &[]),
                seat_def("actor", Role::Captain, Some("orbit"), &[]),
                seat_def("ret_src", Role::Captain, Some("orbit"), &[]),
                seat_def("ret_dst", Role::Captain, Some("orbit"), &[]),
            ]),
            110,
            Some("0-colonel"),
        )?;
        g_b.roster().apply(
            &roster_with(vec![
                seat_def("receiver", Role::Captain, Some("docs"), &["docs", "infra"]),
                seat_def("single", Role::Captain, Some("docs"), &[]),
                seat_def("unscoped", Role::Sergeant, None, &[]),
                seat_def("actor", Role::Captain, Some("docs"), &[]),
                seat_def("ret_src", Role::Captain, Some("docs"), &[]),
                seat_def("ret_dst", Role::Captain, Some("docs"), &[]),
            ]),
            110,
            Some("0-colonel"),
        )?;
        let _ = g_a.seats().bind("mover", Some(&sess_multi))?;
        let _ = g_a.seats().bind("single", Some(&sess_single))?;
        let _ = g_a.seats().bind("unscoped", Some(&sess_unscoped))?;
        let _ = g_a.seats().bind("ghost", Some(&sess_ghost))?;
        let _ = g_a.seats().retire_planned("ret_src", 111)?;
        let _ = g_b.seats().retire_planned("ret_dst", 111)?;

        let mut req_bound = sample_request("req-bound", "Bound request", "mover", 112);
        req_bound.class = "release".to_owned();
        req_bound.workspace = "orbit".to_owned();
        req_bound.binds = vec!["orbit".to_owned(), "canon".to_owned()];
        g_a.requests().insert(&req_bound)?;

        let mut req_single = sample_request("req-single", "Single request", "mover", 113);
        req_single.class = "release".to_owned();
        req_single.workspace = "orbit".to_owned();
        req_single.binds = vec!["orbit".to_owned()];
        g_a.requests().insert(&req_single)?;

        let mut req_all = sample_request("req-all", "All request", "mover", 114);
        req_all.class = "release".to_owned();
        req_all.workspace = "all".to_owned();
        req_all.binds = vec!["all".to_owned()];
        g_a.requests().insert(&req_all)?;
        Ok(())
    })?;

    // Grants for `actor` in alpha and beta.
    let a_tr_all = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "all",
        120,
    )?;
    let b_tr_all = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "all",
        120,
    )?;
    let a_tr_orbit = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "orbit",
        120,
    )?;
    let a_tr_docs = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "docs",
        120,
    )?;
    let b_tr_docs = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "docs",
        120,
    )?;
    let b_tr_orbit = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "orbit",
        120,
    )?;
    let a_wrong_cls = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "deploy",
        "all",
        120,
    )?;
    let b_wrong_cls = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "deploy",
        "all",
        120,
    )?;

    let a_rel_all = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "release",
        "all",
        120,
    )?;
    let b_rel_all = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "release",
        "all",
        120,
    )?;
    let a_rel_orbit = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "release",
        "orbit",
        120,
    )?;
    let b_rel_orbit = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "release",
        "orbit",
        120,
    )?;
    let a_rel_docs = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "release",
        "docs",
        120,
    )?;
    let b_rel_docs = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "release",
        "docs",
        120,
    )?;

    // Unrevoked broad grants for seats retired in one group each.
    let a_ret_src_tr = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "ret_src",
        "transfer",
        "all",
        121,
    )?;
    let b_ret_src_tr = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "ret_src",
        "transfer",
        "all",
        121,
    )?;
    let a_ret_dst_tr = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "ret_dst",
        "transfer",
        "all",
        121,
    )?;
    let b_ret_dst_tr = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "ret_dst",
        "transfer",
        "all",
        121,
    )?;
    let a_ret_src_rel = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "ret_src",
        "release",
        "all",
        121,
    )?;
    let b_ret_src_rel = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "ret_src",
        "release",
        "all",
        121,
    )?;
    let a_ret_dst_rel = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "ret_dst",
        "release",
        "all",
        121,
    )?;
    let b_ret_dst_rel = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "ret_dst",
        "release",
        "all",
        121,
    )?;

    // Active non-target grant for `unscoped` lets us verify target mismatch at both endpoints.
    let a_other_actor_tr = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "unscoped",
        "transfer",
        "all",
        122,
    )?;

    // Revoked grants at either end must fail with their revoked state and scope.
    let a_revoked = insert_entry(
        &home,
        &alpha,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "all",
        122,
    )?;
    let b_revoked = insert_entry(
        &home,
        &beta,
        GrantEffect::Grant,
        "actor",
        "transfer",
        "all",
        122,
    )?;
    home.write(|tx| {
        let _ = tx
            .group(&alpha)?
            .grants()
            .revoke(a_revoked, Some("admiral"), 123)?;
        let _ = tx
            .group(&beta)?
            .grants()
            .revoke(b_revoked, Some("admiral"), 123)?;
        Ok(())
    })?;

    let assert_session_refused = |label: &str,
                                  source_seat: &str,
                                  dest_seat: &str,
                                  session: &SessionId,
                                  actor: &str,
                                  src_grant: i64,
                                  dst_grant: i64,
                                  expected: &[String],
                                  absent: &[&str]|
     -> Result<(), Box<dyn std::error::Error>> {
        let err = home
            .write(|tx| {
                tx.transfer().transfer_session(&TransferSession {
                    source_group: &alpha,
                    source_seat,
                    expected_source_generation: 1,
                    destination_group: &beta,
                    destination_seat: dest_seat,
                    expected_destination_generation: None,
                    session,
                    authorization: TransferAuthorization::Delegated {
                        actor,
                        source_grant_id: src_grant,
                        destination_grant_id: dst_grant,
                    },
                    reason: label,
                    at: 130,
                })
            })
            .err()
            .ok_or_else(|| format!("{label}: expected transfer_unauthorized"))?;
        assert_eq!(err.kind(), Kind::Refused, "{label}");
        assert_eq!(err.code(), "transfer_unauthorized", "{label}");
        let msg = err.to_string();
        for part in expected {
            assert!(msg.contains(part), "{label}: expected {part:?} in {msg:?}");
        }
        for part in absent {
            assert!(
                !msg.contains(part),
                "{label}: unexpected {part:?} in {msg:?}"
            );
        }
        let snap = home.read_strict()?;
        assert!(
            snap.verify_session_route(&alpha, source_seat, 1, session)?,
            "{label}: source session route changed"
        );
        assert!(
            snap.group(&beta)?.seats().get(dest_seat)?.is_none(),
            "{label}: destination seat mutated"
        );
        assert!(
            snap.transfers().list()?.is_empty(),
            "{label}: transfer log mutated"
        );
        Ok(())
    };

    // Session transfer refusal table.
    let session_refusals = [
        (
            "src missing grant",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            9999,
            b_tr_all,
            vec![
                "source grant #9999".to_owned(),
                "does not exist in group `g-alpha`".to_owned(),
                "class `transfer`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["destination", "g-beta", "`docs`"],
        ),
        (
            "dst missing grant",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_all,
            9999,
            vec![
                "destination grant #9999".to_owned(),
                "does not exist in group `g-beta`".to_owned(),
                "class `transfer`".to_owned(),
                "workspace(s) `docs`, `infra`".to_owned(),
            ],
            vec!["source", "g-alpha", "`orbit`"],
        ),
        (
            "src revoked grant",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_revoked,
            b_tr_all,
            vec![
                format!("source grant #{a_revoked} in group `g-alpha`"),
                "status `revoked`".to_owned(),
                "class `transfer`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["destination", "g-beta", "`docs`"],
        ),
        (
            "dst revoked grant",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_all,
            b_revoked,
            vec![
                format!("destination grant #{b_revoked} in group `g-beta`"),
                "status `revoked`".to_owned(),
                "class `transfer`".to_owned(),
                "workspace(s) `docs`, `infra`".to_owned(),
            ],
            vec!["source", "g-alpha", "`orbit`"],
        ),
        (
            "src class mismatch",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_wrong_cls,
            b_tr_all,
            vec![
                format!("source grant #{a_wrong_cls} in group `g-alpha`"),
                "covers class `deploy`".to_owned(),
                "required class `transfer`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["destination", "g-beta", "`docs`"],
        ),
        (
            "dst class mismatch",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_all,
            b_wrong_cls,
            vec![
                format!("destination grant #{b_wrong_cls} in group `g-beta`"),
                "covers class `deploy`".to_owned(),
                "required class `transfer`".to_owned(),
                "workspace(s) `docs`, `infra`".to_owned(),
            ],
            vec!["source", "g-alpha", "`orbit`"],
        ),
        (
            "src workspace mismatch",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_docs,
            b_tr_all,
            vec![
                format!("source grant #{a_tr_docs} in group `g-alpha`"),
                "covers workspace `docs`".to_owned(),
                "required workspace(s) `orbit`, `canon`".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["destination", "g-beta", "`infra`", "missing"],
        ),
        (
            "dst workspace mismatch",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_all,
            b_tr_orbit,
            vec![
                format!("destination grant #{b_tr_orbit} in group `g-beta`"),
                "covers workspace `orbit`".to_owned(),
                "required workspace(s) `docs`, `infra`".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["source", "g-alpha", "`canon`", "missing"],
        ),
        (
            "src uncovered extra workspace",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_orbit,
            b_tr_all,
            vec![
                format!("source grant #{a_tr_orbit} in group `g-alpha`"),
                "covers workspace `orbit`".to_owned(),
                "required workspace(s) `orbit`, `canon`".to_owned(),
                "(missing `canon`)".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["destination", "g-beta", "`docs`"],
        ),
        (
            "dst uncovered extra workspace",
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_all,
            b_tr_docs,
            vec![
                format!("destination grant #{b_tr_docs} in group `g-beta`"),
                "covers workspace `docs`".to_owned(),
                "required workspace(s) `docs`, `infra`".to_owned(),
                "(missing `infra`)".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["source", "g-alpha", "`orbit`"],
        ),
        (
            "src seat absent from roster",
            "ghost",
            "receiver",
            &sess_ghost,
            "actor",
            a_tr_all,
            b_tr_all,
            vec![
                "source seat `ghost` in group `g-alpha`".to_owned(),
                "absent from the applied roster".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["destination", "g-beta", "receiver"],
        ),
        (
            "dst seat absent from roster",
            "mover",
            "ghost",
            &sess_multi,
            "actor",
            a_tr_all,
            b_tr_all,
            vec![
                "destination seat `ghost` in group `g-beta`".to_owned(),
                "absent from the applied roster".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["source", "g-alpha", "mover"],
        ),
        (
            "src seat unscoped in roster",
            "unscoped",
            "receiver",
            &sess_unscoped,
            "actor",
            a_tr_all,
            b_tr_all,
            vec![
                "source seat `unscoped` in group `g-alpha`".to_owned(),
                "no assigned workspaces in the applied roster".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["destination", "g-beta", "receiver"],
        ),
        (
            "dst seat unscoped in roster",
            "mover",
            "unscoped",
            &sess_multi,
            "actor",
            a_tr_all,
            b_tr_all,
            vec![
                "destination seat `unscoped` in group `g-beta`".to_owned(),
                "no assigned workspaces in the applied roster".to_owned(),
                "class `transfer`".to_owned(),
            ],
            vec!["source", "g-alpha", "mover"],
        ),
        (
            "src wrong actor",
            "mover",
            "receiver",
            &sess_multi,
            "unscoped",
            a_tr_all,
            b_tr_all,
            vec![
                format!("source grant #{a_tr_all} in group `g-alpha`"),
                "targets seat `actor`".to_owned(),
                "acting seat `unscoped` (role `sergeant`)".to_owned(),
                "class `transfer`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["destination", "g-beta", "`docs`"],
        ),
        (
            "dst wrong actor",
            "mover",
            "receiver",
            &sess_multi,
            "unscoped",
            a_other_actor_tr,
            b_tr_all,
            vec![
                format!("destination grant #{b_tr_all} in group `g-beta`"),
                "targets seat `actor`".to_owned(),
                "acting seat `unscoped` (role `sergeant`)".to_owned(),
                "class `transfer`".to_owned(),
                "workspace(s) `docs`, `infra`".to_owned(),
            ],
            vec!["source", "g-alpha", "`orbit`"],
        ),
        (
            "retired actor in source",
            "mover",
            "receiver",
            &sess_multi,
            "ret_src",
            a_ret_src_tr,
            b_ret_src_tr,
            vec![
                "acting seat `ret_src` in source group `g-alpha` is retired".to_owned(),
                format!("grant #{a_ret_src_tr}"),
                "class `transfer`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["destination", "g-beta", "`docs`"],
        ),
        (
            "retired actor in destination",
            "mover",
            "receiver",
            &sess_multi,
            "ret_dst",
            a_ret_dst_tr,
            b_ret_dst_tr,
            vec![
                "acting seat `ret_dst` in destination group `g-beta` is retired".to_owned(),
                format!("grant #{b_ret_dst_tr}"),
                "class `transfer`".to_owned(),
                "workspace(s) `docs`, `infra`".to_owned(),
            ],
            vec!["source", "g-alpha", "`orbit`"],
        ),
    ];
    for (label, src_seat, dst_seat, session, actor, src_grant, dst_grant, expected, absent) in
        session_refusals
    {
        assert_session_refused(
            label, src_seat, dst_seat, session, actor, src_grant, dst_grant, &expected, &absent,
        )?;
    }

    // Workspace-specific withhold overrides an `all` grant for session transfers at either end.
    for (label, group, endpoint, grant_id, workspace, required_ws, other_group) in [
        (
            "src primary withhold blocks all grant",
            &alpha,
            "source",
            a_tr_all,
            "orbit",
            "`orbit`, `canon`",
            "g-beta",
        ),
        (
            "src extra withhold blocks all grant",
            &alpha,
            "source",
            a_tr_all,
            "canon",
            "`orbit`, `canon`",
            "g-beta",
        ),
        (
            "dst primary withhold blocks all grant",
            &beta,
            "destination",
            b_tr_all,
            "docs",
            "`docs`, `infra`",
            "g-alpha",
        ),
        (
            "dst extra withhold blocks all grant",
            &beta,
            "destination",
            b_tr_all,
            "infra",
            "`docs`, `infra`",
            "g-alpha",
        ),
    ] {
        let withhold = insert_entry(
            &home,
            group,
            GrantEffect::Withhold,
            "actor",
            "transfer",
            workspace,
            131,
        )?;
        let expected = [
            "acting seat `actor`".to_owned(),
            format!("{endpoint} group `{group}`"),
            format!("class `transfer` workspace `{workspace}`"),
            format!("grant #{grant_id}"),
            format!("required workspace(s) {required_ws}"),
        ];
        assert_session_refused(
            label,
            "mover",
            "receiver",
            &sess_multi,
            "actor",
            a_tr_all,
            b_tr_all,
            &expected,
            &[other_group],
        )?;
        home.write_group(group, |tx| {
            let _ = tx.grants().revoke(withhold, Some("admiral"), 132)?;
            Ok(())
        })?;
    }

    let assert_request_refused = |label: &str,
                                  request_id: &str,
                                  actor: &str,
                                  src_grant: i64,
                                  dst_grant: i64,
                                  expected: &[String],
                                  absent: &[&str]|
     -> Result<(), Box<dyn std::error::Error>> {
        let err = home
            .write(|tx| {
                tx.transfer().transfer_request(&TransferRequest {
                    source_group: &alpha,
                    destination_group: &beta,
                    request_id,
                    destination_holder: Some("receiver"),
                    authorization: TransferAuthorization::Delegated {
                        actor,
                        source_grant_id: src_grant,
                        destination_grant_id: dst_grant,
                    },
                    reason: label,
                    at: 140,
                })
            })
            .err()
            .ok_or_else(|| format!("{label}: expected transfer_unauthorized"))?;
        assert_eq!(err.kind(), Kind::Refused, "{label}");
        assert_eq!(err.code(), "transfer_unauthorized", "{label}");
        let msg = err.to_string();
        for part in expected {
            assert!(msg.contains(part), "{label}: expected {part:?} in {msg:?}");
        }
        for part in absent {
            assert!(
                !msg.contains(part),
                "{label}: unexpected {part:?} in {msg:?}"
            );
        }
        let snap = home.read_strict()?;
        assert!(
            snap.group(&alpha)?.requests().get(request_id)?.is_some(),
            "{label}: request disappeared from source"
        );
        assert!(
            snap.group(&beta)?.requests().get(request_id)?.is_none(),
            "{label}: request appeared in destination"
        );
        assert!(
            snap.transfers().list()?.is_empty(),
            "{label}: transfer log mutated"
        );
        Ok(())
    };

    // Request transfer refusal table.
    let request_refusals = [
        (
            "req src class mismatch",
            "req-bound",
            "actor",
            a_wrong_cls,
            b_rel_all,
            vec![
                format!("source grant #{a_wrong_cls} in group `g-alpha`"),
                "covers class `deploy`".to_owned(),
                "required class `release`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["destination", "g-beta"],
        ),
        (
            "req dst class mismatch",
            "req-bound",
            "actor",
            a_rel_all,
            b_wrong_cls,
            vec![
                format!("destination grant #{b_wrong_cls} in group `g-beta`"),
                "covers class `deploy`".to_owned(),
                "required class `release`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["source", "g-alpha"],
        ),
        (
            "req src workspace mismatch",
            "req-bound",
            "actor",
            a_rel_docs,
            b_rel_all,
            vec![
                format!("source grant #{a_rel_docs} in group `g-alpha`"),
                "covers workspace `docs`".to_owned(),
                "required workspace(s) `orbit`, `canon`".to_owned(),
                "class `release`".to_owned(),
            ],
            vec!["destination", "g-beta", "missing"],
        ),
        (
            "req dst workspace mismatch",
            "req-bound",
            "actor",
            a_rel_all,
            b_rel_docs,
            vec![
                format!("destination grant #{b_rel_docs} in group `g-beta`"),
                "covers workspace `docs`".to_owned(),
                "required workspace(s) `orbit`, `canon`".to_owned(),
                "class `release`".to_owned(),
            ],
            vec!["source", "g-alpha", "missing"],
        ),
        (
            "req src uncovered bind",
            "req-bound",
            "actor",
            a_rel_orbit,
            b_rel_all,
            vec![
                format!("source grant #{a_rel_orbit} in group `g-alpha`"),
                "covers workspace `orbit`".to_owned(),
                "required workspace(s) `orbit`, `canon`".to_owned(),
                "(missing `canon`)".to_owned(),
                "class `release`".to_owned(),
            ],
            vec!["destination", "g-beta"],
        ),
        (
            "req dst uncovered bind",
            "req-bound",
            "actor",
            a_rel_all,
            b_rel_orbit,
            vec![
                format!("destination grant #{b_rel_orbit} in group `g-beta`"),
                "covers workspace `orbit`".to_owned(),
                "required workspace(s) `orbit`, `canon`".to_owned(),
                "(missing `canon`)".to_owned(),
                "class `release`".to_owned(),
            ],
            vec!["source", "g-alpha"],
        ),
        (
            "req retired actor in source",
            "req-bound",
            "ret_src",
            a_ret_src_rel,
            b_ret_src_rel,
            vec![
                "acting seat `ret_src` in source group `g-alpha` is retired".to_owned(),
                format!("grant #{a_ret_src_rel}"),
                "class `release`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["destination", "g-beta"],
        ),
        (
            "req retired actor in destination",
            "req-bound",
            "ret_dst",
            a_ret_dst_rel,
            b_ret_dst_rel,
            vec![
                "acting seat `ret_dst` in destination group `g-beta` is retired".to_owned(),
                format!("grant #{b_ret_dst_rel}"),
                "class `release`".to_owned(),
                "workspace(s) `orbit`, `canon`".to_owned(),
            ],
            vec!["source", "g-alpha"],
        ),
    ];
    for (label, req_id, actor, src_grant, dst_grant, expected, absent) in request_refusals {
        assert_request_refused(
            label, req_id, actor, src_grant, dst_grant, &expected, &absent,
        )?;
    }

    // Workspace-specific withhold overrides an `all` grant for request transfers (including `all`
    // target requests).
    for (label, group, endpoint, grant_id, req_id, workspace, required_ws, other_group) in [
        (
            "req src bound withhold blocks all grant",
            &alpha,
            "source",
            a_rel_all,
            "req-bound",
            "canon",
            "`orbit`, `canon`",
            "g-beta",
        ),
        (
            "req dst primary withhold blocks all grant",
            &beta,
            "destination",
            b_rel_all,
            "req-bound",
            "orbit",
            "`orbit`, `canon`",
            "g-alpha",
        ),
        (
            "req specific withhold blocks all-workspace request",
            &alpha,
            "source",
            a_rel_all,
            "req-all",
            "orbit",
            "`all`",
            "g-beta",
        ),
    ] {
        let withhold = insert_entry(
            &home,
            group,
            GrantEffect::Withhold,
            "actor",
            "release",
            workspace,
            141,
        )?;
        let expected = [
            "acting seat `actor`".to_owned(),
            format!("{endpoint} group `{group}`"),
            format!("class `release` workspace `{workspace}`"),
            format!("grant #{grant_id}"),
            format!("required workspace(s) {required_ws}"),
        ];
        assert_request_refused(
            label,
            req_id,
            "actor",
            a_rel_all,
            b_rel_all,
            &expected,
            &[other_group],
        )?;
        home.write_group(group, |tx| {
            let _ = tx.grants().revoke(withhold, Some("admiral"), 142)?;
            Ok(())
        })?;
    }

    // An unrelated workspace withhold does not block properly scoped transfers.
    let _ = insert_entry(
        &home,
        &alpha,
        GrantEffect::Withhold,
        "actor",
        "transfer",
        "unrelated",
        145,
    )?;
    let _ = insert_entry(
        &home,
        &beta,
        GrantEffect::Withhold,
        "actor",
        "release",
        "unrelated",
        145,
    )?;

    // Allow with exact single-workspace grants on both ends for both transfer kinds.
    let single_session = home.write(|tx| {
        tx.transfer().transfer_session(&TransferSession {
            source_group: &alpha,
            source_seat: "single",
            expected_source_generation: 1,
            destination_group: &beta,
            destination_seat: "single",
            expected_destination_generation: None,
            session: &sess_single,
            authorization: TransferAuthorization::Delegated {
                actor: "actor",
                source_grant_id: a_tr_orbit,
                destination_grant_id: b_tr_docs,
            },
            reason: "allow exact scoped session transfer",
            at: 150,
        })
    })?;
    assert_eq!(single_session.transfer.kind, TransferKind::Session);
    assert_eq!(
        single_session.destination.session_id.as_ref(),
        Some(&sess_single)
    );

    let multi_session = home.write(|tx| {
        tx.transfer().transfer_session(&TransferSession {
            source_group: &alpha,
            source_seat: "mover",
            expected_source_generation: 1,
            destination_group: &beta,
            destination_seat: "receiver",
            expected_destination_generation: None,
            session: &sess_multi,
            authorization: TransferAuthorization::Delegated {
                actor: "actor",
                source_grant_id: a_tr_all,
                destination_grant_id: b_tr_all,
            },
            reason: "allow multi-workspace session transfer under all grants",
            at: 151,
        })
    })?;
    assert_eq!(multi_session.transfer.kind, TransferKind::Session);

    // Direct operator path remains allowed even for a seat absent from the applied roster.
    let operator_session = home.write(|tx| {
        tx.transfer().transfer_session(&TransferSession {
            source_group: &alpha,
            source_seat: "ghost",
            expected_source_generation: 1,
            destination_group: &beta,
            destination_seat: "ghost",
            expected_destination_generation: None,
            session: &sess_ghost,
            authorization: TransferAuthorization::Operator {
                actor: "admiral",
                source: "direct operator order",
            },
            reason: "operator bypasses delegated roster scope",
            at: 152,
        })
    })?;
    assert_eq!(operator_session.transfer.auth_kind, "operator");

    let single_req = home.write(|tx| {
        tx.transfer().transfer_request(&TransferRequest {
            source_group: &alpha,
            destination_group: &beta,
            request_id: "req-single",
            destination_holder: Some("receiver"),
            authorization: TransferAuthorization::Delegated {
                actor: "actor",
                source_grant_id: a_rel_orbit,
                destination_grant_id: b_rel_orbit,
            },
            reason: "allow exact scoped request transfer",
            at: 153,
        })
    })?;
    assert_eq!(single_req.kind, TransferKind::Request);
    assert_eq!(single_req.source_grant_id, Some(a_rel_orbit));
    assert_eq!(single_req.destination_grant_id, Some(b_rel_orbit));

    let bound_req = home.write(|tx| {
        tx.transfer().transfer_request(&TransferRequest {
            source_group: &alpha,
            destination_group: &beta,
            request_id: "req-bound",
            destination_holder: Some("receiver"),
            authorization: TransferAuthorization::Delegated {
                actor: "actor",
                source_grant_id: a_rel_all,
                destination_grant_id: b_rel_all,
            },
            reason: "allow bound request transfer under all grants",
            at: 154,
        })
    })?;
    assert_eq!(bound_req.kind, TransferKind::Request);
    assert_eq!(bound_req.source_grant_id, Some(a_rel_all));
    assert_eq!(bound_req.destination_grant_id, Some(b_rel_all));

    let snap = home.read_strict()?;
    assert_eq!(snap.transfers().list()?.len(), 5);
    assert!(snap.group(&alpha)?.requests().get("req-single")?.is_none());
    assert!(snap.group(&beta)?.requests().get("req-single")?.is_some());
    assert!(snap.group(&alpha)?.requests().get("req-bound")?.is_none());
    assert!(snap.group(&beta)?.requests().get("req-bound")?.is_some());
    Ok(())
}

#[test]
fn long_polls_and_host_work_run_outside_write_locks_with_bounded_contention()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let alpha = open_scribe_group(&home, "g-alpha", "open-alpha", 100)?;
    let beta = open_scribe_group(&home, "g-beta", "open-beta", 101)?;
    let sess_a1 = SessionId::try_new("sess-alpha-1")?;
    let sess_a2 = SessionId::try_new("sess-alpha-2")?;
    let sess_b = SessionId::try_new("sess-beta-1")?;

    // Short write tx 1: bind seats, claim hook waiter and watch reader lease, add watch.
    let (waiter_token, watch_lease_id) = home.write_group(&alpha, |tx| {
        let bound = tx.seats().bind("captain", Some(&sess_a1))?;
        assert_eq!(bound.seat.generation, 1);
        let token = tx
            .hook_waiter()
            .claim_for_generation("captain", 1, &sess_a1, 501, 110, 300)?
            .ok_or_else(|| test_err("expected waiter token"))?;
        let _ = tx.watch().put(&NewWatch {
            recipient: "captain",
            name: "ci",
            command: "echo probe",
            cwd: "/work",
            every: 60,
            added_by: "captain",
            added_at: 110,
        })?;
        let (lease, role) = tx.watch_reader().register("captain", 501, 110, 300)?;
        assert!(matches!(role, WatchRole::Reader));
        Ok((token, lease))
    })?;

    // 1. Long poll snapshot + simulated host work happen OUTSIDE any write lock.
    let poll_snapshot = home.read()?;
    let observed_watch = poll_snapshot.group(&alpha)?.watch().list()?.remove(0);
    assert!(
        poll_snapshot
            .group(&alpha)?
            .hook_waiter()
            .holds_lease_for_generation("captain", waiter_token, 1, &sess_a1, 115)?
    );

    // While poll_snapshot stays open and host work is in flight, writes to g-beta and g-alpha
    // commit freely without blocking on the read snapshot.
    let writer_dir = home_dir.clone();
    let alpha_for_thread = alpha.clone();
    let beta_for_thread = beta.clone();
    let sess_a2_for_thread = sess_a2.clone();
    let sess_b_for_thread = sess_b.clone();
    let concurrent_writes = thread::spawn(move || -> Result<(), cw_base::Error> {
        let writer_home = HomeStore::open(&writer_dir)?;
        writer_home.write_group(&beta_for_thread, |tx| {
            let _ = tx.seats().bind("captain", Some(&sess_b_for_thread))?;
            let _ = tx
                .messages()
                .insert("0-colonel", "captain", "beta-live", "unblocked", 120)?;
            Ok(())
        })?;
        writer_home.write_group(&alpha_for_thread, |tx| {
            let _ = tx.messages().insert(
                "0-colonel",
                "captain",
                "alpha-live",
                "arrived during poll",
                121,
            )?;
            // Replace occupant (gen 1 -> 2) and edit the watch definition while host work runs.
            let _ = tx
                .seats()
                .bind_if_generation("captain", 1, Some(&sess_a2_for_thread))?;
            let _ = tx.watch().set_state("captain", "ci", WatchState::Paused)?;
            let _ = tx.watch().set_state("captain", "ci", WatchState::On)?;
            Ok(())
        })?;
        Ok(())
    });
    concurrent_writes
        .join()
        .map_err(|_| "concurrent writer thread panicked")??;
    drop(poll_snapshot);

    // After host work returns, the short commit tx detects both stale occupant generation and
    // stale watch revision and commits neither stale mutation.
    home.write_group(&alpha, |tx| {
        assert!(!tx.hook_waiter().holds_lease_for_generation(
            "captain",
            waiter_token,
            1,
            &sess_a1,
            125
        )?);
        assert!(tx.watch_reader().holds_lease(watch_lease_id, 125)?);
        assert!(
            !tx.watch()
                .record_read(&observed_watch, 125, "stale probe")?
        );
        Ok(())
    })?;
    assert_eq!(
        home.read_strict()?.group(&alpha)?.watch().list()?[0].last_read,
        None
    );

    // 2. Bounded lock wait reports Kind::Busy deterministically when a writer holds the lock.
    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let holder_dir = home_dir.clone();
    let alpha_holder = alpha.clone();
    let lock_holder = thread::spawn(move || -> Result<(), cw_base::Error> {
        let holder_home = HomeStore::open(&holder_dir)?;
        holder_home.write_group(&alpha_holder, |tx| {
            let _ = tx.seats().touch("captain", 130)?;
            let _ = locked_tx.send(());
            let _ = release_rx.recv();
            Ok(())
        })
    });

    locked_rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "lock holder never entered write transaction")?;

    let contender = HomeStore::open(&home_dir)?.with_lock_wait(Duration::from_millis(50));
    let busy_err = contender
        .write_group(&beta, |tx| tx.seats().touch("captain", 131))
        .err()
        .ok_or("contending writer should hit bounded lock wait")?;
    assert_eq!(busy_err.kind(), Kind::Busy);

    let _ = release_tx.send(());
    lock_holder
        .join()
        .map_err(|_| "lock holder thread panicked")??;

    // Once the holder commits and releases the lock, retrying the idempotent write succeeds.
    assert!(contender.write_group(&beta, |tx| tx.seats().touch("captain", 132))?);
    Ok(())
}

#[test]
fn indexed_session_routing_history_races_and_mid_transfer_failure_rollback()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::{Arc, Barrier};

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;

    let alpha = open_scribe_group(&home, "g-route-alpha", "att-route-alpha", 100)?;
    let beta = open_scribe_group(&home, "g-route-beta", "att-route-beta", 100)?;

    let s1 = SessionId::try_new("sess-route-1")?;
    let s2 = SessionId::try_new("sess-route-2")?;
    let s3 = SessionId::try_new("sess-route-3")?;

    // 1. Join, idempotent re-join, conditional rebind, in-group move, and retirement record
    //    atomic generation bumps, indexed routes, and full occupant history.
    home.write_group(&alpha, |tx| {
        let joined = tx.seats().bind_at("captain", Some(&s1), 101)?;
        assert_eq!(joined.seat.generation, 1);
        assert_eq!(joined.replaced_session, None);
        assert!(tx.seats().verify_session_route("captain", 1, &s1)?);

        let same = tx.seats().bind_at("captain", Some(&s1), 102)?;
        assert_eq!(same.seat.generation, 1);
        assert_eq!(same.replaced_session, None);

        let rebound = tx
            .seats()
            .bind_if_generation_at("captain", 1, Some(&s2), 110)?;
        assert_eq!(rebound.seat.generation, 2);
        assert_eq!(rebound.replaced_session.as_deref(), Some("sess-route-1"));
        assert!(!tx.seats().verify_session_route("captain", 1, &s1)?);
        assert!(tx.seats().verify_session_route("captain", 2, &s2)?);

        // Stale generation refuses rebind without mutating seat or route.
        let stale = tx
            .seats()
            .bind_if_generation_at("captain", 1, Some(&s3), 111)
            .err()
            .ok_or_else(|| test_err("stale generation rebind must fail"))?;
        assert_eq!(stale.code(), "stale_seat_generation");

        // Moving s2 to lieutenant in the same group atomically unbinds captain (gen 3).
        let moved = tx.seats().bind_at("lieutenant", Some(&s2), 120)?;
        assert_eq!(moved.seat.generation, 1);
        assert_eq!(
            tx.seats()
                .get("captain")?
                .map(|seat| (seat.generation, seat.session_id)),
            Some((3, None))
        );

        // Retire lieutenant atomically with generation bump and route removal.
        let retired = tx.seats().retire("lieutenant", 1, 130)?;
        assert_eq!(retired.generation, 2);
        assert_eq!(retired.retired_at, Some(130));
        assert_eq!(retired.session_id, None);
        assert!(!tx.seats().verify_session_route("lieutenant", 1, &s2)?);
        let reuse = tx
            .seats()
            .bind_at("lieutenant", Some(&s3), 131)
            .err()
            .ok_or_else(|| test_err("retired seat cannot be reused"))?;
        assert_eq!(reuse.code(), "seat_retired");
        Ok(())
    })?;

    let snap = home.read()?;
    assert_eq!(snap.session_route(&s1)?, None);
    assert_eq!(snap.session_route(&s2)?, None);
    let cap_history = snap.group(&alpha)?.seats().history("captain")?;
    assert_eq!(
        cap_history
            .iter()
            .map(|entry| (entry.generation, entry.event))
            .collect::<Vec<_>>(),
        vec![
            (1, SeatHistoryEvent::Join),
            (2, SeatHistoryEvent::Rebind),
            (3, SeatHistoryEvent::Unbind),
        ]
    );
    let lt_history = snap.group(&alpha)?.seats().history("lieutenant")?;
    assert_eq!(
        lt_history
            .iter()
            .map(|entry| (entry.generation, entry.event))
            .collect::<Vec<_>>(),
        vec![(1, SeatHistoryEvent::Join), (2, SeatHistoryEvent::Retire)]
    );
    assert_eq!(snap.session_history(&s2)?.len(), 4);
    drop(snap);

    // 2. Mid-transfer failure rolls back source route, seat generation, waiter lease and history.
    home.write_group(&alpha, |tx| {
        let bound = tx.seats().bind_at("mover", Some(&s3), 200)?;
        assert_eq!(bound.seat.generation, 1);
        let token = tx
            .hook_waiter()
            .claim_for_generation("mover", 1, &s3, 42, 200, 245)?
            .ok_or_else(|| test_err("mover waiter claim must succeed"))?;
        assert_eq!(token, 1);
        Ok(())
    })?;

    let raw = Connection::open(home.db_path())?;
    raw.execute_batch(
        "CREATE TRIGGER fail_transfer_midway BEFORE INSERT ON group_transfer
         BEGIN
             SELECT RAISE(ABORT, 'simulated mid-transfer failure');
         END;",
    )?;
    let failed_transfer = home.write(|tx| {
        tx.transfer().transfer_session(&TransferSession {
            source_group: &alpha,
            source_seat: "mover",
            expected_source_generation: 1,
            destination_group: &beta,
            destination_seat: "receiver",
            expected_destination_generation: None,
            session: &s3,
            authorization: TransferAuthorization::Operator {
                actor: "0-colonel",
                source: "operator-order",
            },
            reason: "mid-transfer rollback check",
            at: 210,
        })
    });
    assert!(failed_transfer.is_err());

    // Source seat, indexed route, waiter lease, history, and destination must be completely intact.
    let after_abort = home.read()?;
    assert!(after_abort.verify_session_route(&alpha, "mover", 1, &s3)?);
    assert!(
        after_abort
            .group(&alpha)?
            .hook_waiter()
            .holds_lease_for_generation("mover", 1, 1, &s3, 210)?
    );
    assert_eq!(
        after_abort.group(&alpha)?.seats().history("mover")?.len(),
        1
    );
    assert_eq!(after_abort.group(&beta)?.seats().get("receiver")?, None);
    assert!(after_abort.transfers().list()?.is_empty());
    drop(after_abort);

    // Removing the fault lets the exact transfer commit atomically.
    raw.execute_batch("DROP TRIGGER fail_transfer_midway;")?;
    let outcome = home.write(|tx| {
        tx.transfer().transfer_session(&TransferSession {
            source_group: &alpha,
            source_seat: "mover",
            expected_source_generation: 1,
            destination_group: &beta,
            destination_seat: "receiver",
            expected_destination_generation: None,
            session: &s3,
            authorization: TransferAuthorization::Operator {
                actor: "0-colonel",
                source: "operator-order",
            },
            reason: "retry transfer after fault clears",
            at: 220,
        })
    })?;
    assert_eq!(outcome.source.generation, 2);
    assert_eq!(outcome.source.session_id, None);
    assert_eq!(outcome.destination.generation, 1);
    assert_eq!(outcome.destination.session_id.as_ref(), Some(&s3));
    let after_commit = home.read()?;
    assert!(!after_commit.verify_session_route(&alpha, "mover", 1, &s3)?);
    assert!(after_commit.verify_session_route(&beta, "receiver", 1, &s3)?);
    assert_eq!(
        after_commit
            .group(&alpha)?
            .seats()
            .history("mover")?
            .last()
            .map(|entry| entry.event),
        Some(SeatHistoryEvent::TransferOut)
    );
    assert_eq!(
        after_commit
            .group(&beta)?
            .seats()
            .history("receiver")?
            .last()
            .map(|entry| entry.event),
        Some(SeatHistoryEvent::TransferIn)
    );
    drop(after_commit);

    // 3. Stale indexed route (divergent generation) is rejected by session_route and waiter checks.
    raw.execute(
        "UPDATE group_seat SET generation = 9 WHERE group_id = ?1 AND name = 'receiver'",
        [beta.as_str()],
    )?;
    let stale_snap = home.read()?;
    assert_eq!(stale_snap.session_route(&s3)?, None);
    assert!(!stale_snap.verify_session_route(&beta, "receiver", 1, &s3)?);
    assert!(!stale_snap.verify_session_route(&beta, "receiver", 9, &s3)?);
    drop(stale_snap);
    raw.execute(
        "UPDATE group_seat SET generation = 1 WHERE group_id = ?1 AND name = 'receiver'",
        [beta.as_str()],
    )?;
    drop(raw);

    // 4. Deterministic concurrent join race on the same seat serializes atomically with no files.
    let racers = 4usize;
    let barrier = Arc::new(Barrier::new(racers));
    let mut handles = Vec::with_capacity(racers);
    for idx in 0..racers {
        let dir = home_dir.clone();
        let group = alpha.clone();
        let gate = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> Result<u64, cw_base::Error> {
            let worker = HomeStore::open(&dir)?;
            let sess = SessionId::try_new(format!("racer-sess-{idx}"))
                .map_err(|err| cw_base::Error::new(Kind::Usage, "invalid_session_id", err))?;
            gate.wait();
            worker.write_group(&group, |tx| {
                let res = tx.seats().bind_at(
                    "contested",
                    Some(&sess),
                    300 + i64::try_from(idx).unwrap_or(0),
                )?;
                Ok(res.seat.generation)
            })
        }));
    }
    let mut generations = Vec::with_capacity(racers);
    for handle in handles {
        generations.push(handle.join().map_err(|_| "racer thread panicked")??);
    }
    generations.sort_unstable();
    assert_eq!(generations, vec![1, 2, 3, 4]);

    let final_snap = home.read()?;
    let contested = final_snap
        .group(&alpha)?
        .seats()
        .get("contested")?
        .ok_or("contested seat missing")?;
    assert_eq!(contested.generation, 4);
    let winner_session = contested
        .session_id
        .as_ref()
        .ok_or("contested seat must hold winning session")?;
    assert!(final_snap.verify_session_route(&alpha, "contested", 4, winner_session)?);
    assert_eq!(
        final_snap
            .group(&alpha)?
            .seats()
            .history("contested")?
            .len(),
        4
    );
    for idx in 0..racers {
        let sess = SessionId::try_new(format!("racer-sess-{idx}"))?;
        let routed = final_snap.session_route(&sess)?;
        if &sess == winner_session {
            assert_eq!(routed.as_ref().map(|seat| seat.generation), Some(4));
        } else {
            assert_eq!(routed, None);
        }
    }

    // Zero legacy session files, lock files, rooms, or per-seat directories were created.
    assert!(!home_dir.join("sessions").exists());
    assert!(!home_dir.join("rooms").exists());
    assert!(!home_dir.join("groups").exists());
    Ok(())
}

#[test]
fn compat_room_refuses_absent_symlinked_and_loose_rooms_dir()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let seed_valid_room = |room_root: &Path| -> Result<(), Box<dyn std::error::Error>> {
        let store = Store::create(room_root)?;
        let session = SessionId::try_new("compat-sess-1")?;
        store.write(|tx| {
            tx.seats().bind("0-chief", Some(&session))?;
            tx.messages()
                .insert("0-chief", "admiral", "m-1", "Compat room note.", 400)
        })?;
        drop(store);
        // Warm up WAL sidecars so strict compatibility reads need not recreate them.
        let _ = Store::open(room_root)?.read()?;
        Ok(())
    };

    // Absent <home>/rooms is room_not_found for both compatibility readers.
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    assert!(!home_dir.join("rooms").exists());
    let absent_room_err = home
        .compat_room("legacy-shift")
        .err()
        .ok_or("absent rooms dir should fail compat_room")?;
    assert_eq!(absent_room_err.kind(), Kind::NotFound);
    assert_eq!(absent_room_err.code(), "room_not_found");
    let absent_snap_err = home
        .compat_room_snapshot("legacy-shift")
        .err()
        .ok_or("absent rooms dir should fail compat_room_snapshot")?;
    assert_eq!(absent_snap_err.kind(), Kind::NotFound);
    assert_eq!(absent_snap_err.code(), "room_not_found");

    // A symlinked <home>/rooms refusing before opening a valid private room outside
    // <home> proves the rooms link itself, not the target room, is refused.
    let outside_rooms = root.path().join("outside-rooms");
    let outside_room = outside_rooms.join("legacy-shift");
    seed_valid_room(&outside_room)?;
    let _ = Store::open(&outside_room)?.read()?;
    symlink(&outside_rooms, home_dir.join("rooms"))?;
    let symlinked_room_err = home
        .compat_room("legacy-shift")
        .err()
        .ok_or("symlinked rooms dir should fail compat_room")?;
    assert_eq!(symlinked_room_err.kind(), Kind::Refused);
    assert_eq!(
        home.compat_room_snapshot("legacy-shift")
            .err()
            .ok_or("symlinked rooms dir should fail compat_room_snapshot")?
            .kind(),
        Kind::Refused
    );

    // A 0755 <home>/rooms is refused even though the room inside is valid while the
    // rooms directory stays private.
    let loose_home_dir = root.path().join("loose-home");
    let loose_home = HomeStore::create(&loose_home_dir)?;
    let loose_rooms = loose_home_dir.join("rooms");
    seed_valid_room(&loose_rooms.join("legacy-shift"))?;
    assert!(loose_home.compat_room("legacy-shift").is_ok());
    std::fs::set_permissions(&loose_rooms, std::fs::Permissions::from_mode(0o755))?;
    let loose_room_err = loose_home
        .compat_room("legacy-shift")
        .err()
        .ok_or("0755 rooms dir should fail compat_room")?;
    assert_eq!(loose_room_err.kind(), Kind::Refused);
    assert_eq!(
        loose_home
            .compat_room_snapshot("legacy-shift")
            .err()
            .ok_or("0755 rooms dir should fail compat_room_snapshot")?
            .kind(),
        Kind::Refused
    );
    std::fs::set_permissions(&loose_rooms, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}
