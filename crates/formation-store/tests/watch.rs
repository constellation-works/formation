//! Exercise group watches and the legacy watch reader at the public store boundary.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files; production code reaches files through cw_fs"
)]

use cw_sqlite::rusqlite::Connection;
use formation_store::contract::{
    GROUP_FORMAT_VERSION, GroupIdentityRequest, NewWatch, OpenGroup, WatchHandover, WatchState,
};
use formation_store::{GroupId, HomeStore, OpeningAttempt, Store};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const LEGACY_ROOM_SQL: &str = include_str!("legacy_room.sql");

fn seed_room(root: &Path, extra_sql: &str) -> Result<Store, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(root)?;
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700))?;
    let path = root.join("inbox.sqlite3");
    let conn = Connection::open(&path)?;
    conn.execute_batch(LEGACY_ROOM_SQL)?;
    if !extra_sql.is_empty() {
        conn.execute_batch(extra_sql)?;
    }
    drop(conn);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(Store::open(root)?)
}

fn open_group(home: &HomeStore, id: &str) -> Result<GroupId, Box<dyn std::error::Error>> {
    let group = GroupId::try_new(id)?;
    home.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &OpeningAttempt::try_new(id)?,
        identity: GroupIdentityRequest::Local(Some(&group)),
        title: None,
        actor: None,
        reason: "watch fixture",
        at: 1,
        affected_ids: &[],
        evidence_refs: &[],
    })?;
    Ok(group)
}

fn probe<'a>(recipient: &'a str, command: &'a str) -> NewWatch<'a> {
    NewWatch {
        recipient,
        name: "ci",
        command,
        cwd: "/work",
        every: 30,
        added_by: "alpha",
        added_at: 1,
    }
}

#[test]
fn replacing_a_transferred_watch_fences_its_stale_read() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let group = open_group(&home, "g-watch")?;
    home.write_group(&group, |tx| {
        assert!(!tx.watch().put(&probe("alpha", "original"))?);
        tx.watch().transfer("alpha", "beta", "ci")
    })?;
    let transferred = home.read()?.group(&group)?.watch().list()?.remove(0);
    assert_eq!(transferred.recipient, "beta");

    home.write_group(&group, |tx| {
        assert!(tx.watch().put(&probe("beta", "replacement"))?);
        Ok(())
    })?;
    let accepted = home.write_group(&group, |tx| {
        tx.watch().record_read(&transferred, 10, "stale")
    })?;
    assert!(!accepted);
    let current = home.read()?.group(&group)?.watch().list()?.remove(0);
    assert_eq!(current.command, "replacement");
    assert!(current.revision > transferred.revision);
    assert_eq!(
        (current.last_read, current.last_result.as_deref()),
        (None, None)
    );

    assert!(home.write_group(&group, |tx| tx.watch().record_read(&current, 20, "current"))?);
    let recorded = home.read()?.group(&group)?.watch().list()?.remove(0);
    assert_eq!(
        (recorded.last_read, recorded.last_result.as_deref()),
        (Some(20), Some("current"))
    );
    Ok(())
}

#[test]
fn group_watch_edits_allocate_above_reopened_live_revisions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let path = root.path().join("home");
    let home = HomeStore::create(&path)?;
    let replace = open_group(&home, "g-replace")?;
    let pause = open_group(&home, "g-pause")?;
    let transfer = open_group(&home, "g-transfer")?;
    let separate = open_group(&home, "g-separate")?;
    for group in [&replace, &pause, &transfer, &separate] {
        home.write_group(group, |tx| {
            assert!(!tx.watch().put(&probe("alpha", "original"))?);
            assert!(!tx.watch().put(&probe("other", "unrelated"))?);
            Ok(())
        })?;
    }
    let db = home.db_path();
    drop(home);
    // Older transfers advanced live rows without advancing their group counters.
    assert_eq!(
        Connection::open(db)?.execute(
            "UPDATE group_watch_set SET revision = 10 WHERE recipient = 'other' AND group_id != ?1",
            [separate.as_str()],
        )?,
        3
    );
    let home = HomeStore::open(&path)?;

    assert!(home.write_group(&replace, |tx| {
        tx.watch().put(&probe("alpha", "replacement"))
    })?);
    assert_eq!(
        home.write_group(&pause, |tx| tx.watch().set_state(
            "alpha",
            "ci",
            WatchState::Paused
        ))?,
        Some(true)
    );
    home.write_group(&transfer, |tx| tx.watch().transfer("alpha", "beta", "ci"))?;
    assert!(home.write_group(&separate, |tx| {
        tx.watch().put(&probe("alpha", "replacement"))
    })?);

    let snapshot = home.read()?;
    for group in [&replace, &pause, &transfer] {
        let watches = snapshot.group(group)?.watch().list()?;
        assert_eq!(watches[0].revision, 11, "{group}");
        assert_eq!(watches[1].revision, 10, "{group}");
    }
    let watches = snapshot.group(&separate)?.watch().list()?;
    assert_eq!(
        (watches[0].recipient.as_str(), watches[0].revision),
        ("alpha", 3)
    );
    assert_eq!(
        (watches[1].command.as_str(), watches[1].revision),
        ("unrelated", 2)
    );
    Ok(())
}

#[test]
fn watch_transfer_moves_history_and_rolls_back_on_a_conflicting_failure()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let group = open_group(&home, "g-watch")?;
    home.write_group(&group, |tx| {
        let watch = tx.watch();
        assert!(!watch.put(&probe("alpha", "original"))?);
        assert!(watch.mark_handed("alpha", "ci", "fp-1", 2)?);
        watch.set_absent_reads("alpha", "ci", "fp-1", 2)?;
        assert!(watch.record_failure("alpha", "ci", "prior failure", 3)?);
        assert!(watch.record_failure("beta", "ci", "conflict", 4)?);
        Ok(())
    })?;

    assert!(
        home.write_group(&group, |tx| tx.watch().transfer("alpha", "beta", "ci"))
            .is_err()
    );
    let before = home.read()?.group(&group)?.watch().list()?.remove(0);
    assert_eq!(
        (
            before.recipient.as_str(),
            before.revision,
            before.remembered
        ),
        ("alpha", 1, 1)
    );

    home.write_group(&group, |tx| {
        let watch = tx.watch();
        assert!(!watch.record_failure("alpha", "ci", "rollback probe", 5)?);
        assert!(!watch.record_failure("beta", "ci", "rollback probe", 5)?);
        watch.clear_failure("beta", "ci")?;
        watch.transfer("alpha", "beta", "ci")?;
        assert!(watch.remembered("alpha", "ci")?.is_empty());
        assert!(watch.record_failure("alpha", "ci", "history moved", 6)?);
        Ok(())
    })?;
    home.write_group(&group, |tx| {
        let watch = tx.watch();
        let after = watch.list()?.remove(0);
        assert_eq!(
            (after.recipient.as_str(), after.revision, after.remembered),
            ("beta", 2, 1)
        );
        assert_eq!(
            watch.remembered("beta", "ci")?,
            [WatchHandover {
                fingerprint: "fp-1".to_owned(),
                absent_reads: 2,
            }]
        );
        assert!(!watch.record_failure("beta", "ci", "later failure", 7)?);
        Ok(())
    })?;
    Ok(())
}

#[test]
fn watch_list_orders_by_name_and_recipient_with_remembered_counts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        &root.path().join("room"),
        "INSERT INTO watch_set
            (recipient, name, command, cwd, every, state, added_by, added_at,
             last_read, last_result, revision)
         VALUES
            ('beta', 'ci', 'one', '/work', 120, 'on', 'alpha', 100, NULL, NULL, 1),
            ('alpha', 'ci', 'two', '/work', 30, 'paused', 'beta', 200, 210, 'ok, 0 items', 4),
            ('alpha', 'attention', 'three', '/work', 120, 'on', 'beta', 100, NULL, NULL, 2);
         INSERT INTO watch_handover (seat, probe, fingerprint, handed_at)
         VALUES
            ('alpha', 'ci', 'fp-1', 100),
            ('alpha', 'ci', 'fp-2', 100),
            ('beta', 'ci', 'fp-1', 100);",
    )?;

    let watches = store.read_compat()?.watch().list()?;
    let keys: Vec<_> = watches
        .iter()
        .map(|watch| (watch.name.as_str(), watch.recipient.as_str()))
        .collect();
    assert_eq!(
        keys,
        [("attention", "alpha"), ("ci", "alpha"), ("ci", "beta")]
    );
    assert_eq!(watches[0].added_by, "beta");
    assert_eq!(watches[0].cwd, "/work");
    assert_eq!(watches[0].every, 120);
    assert_eq!(watches[0].state, WatchState::On);
    assert_eq!(
        (watches[0].last_read, watches[0].last_result.as_deref()),
        (None, None)
    );
    assert_eq!(
        (
            watches[1].command.as_str(),
            watches[1].every,
            watches[1].state,
            watches[1].remembered,
            watches[1].last_read,
            watches[1].last_result.as_deref(),
            watches[1].revision,
        ),
        (
            "two",
            30,
            WatchState::Paused,
            2,
            Some(210),
            Some("ok, 0 items"),
            4
        )
    );
    assert_eq!(watches[2].remembered, 1);
    Ok(())
}

#[test]
fn watch_readers_and_holds_lease_reflect_active_standby_and_expired_participants()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        &root.path().join("room"),
        "INSERT INTO watch_participant (id, seat, pid, heartbeat, expires_at)
         VALUES
            (1, 'alpha', 10, 40, 90),
            (2, 'beta', 11, 45, 95),
            (3, 'gamma', 12, 10, 44);
         UPDATE watch_reader SET reader_id = 1, stopped_at = NULL, released_at = NULL;",
    )?;

    let snap = store.read_compat()?;
    let watch = snap.watch();
    assert!(watch.holds_lease(1, 47)?);
    assert!(!watch.holds_lease(1, 90)?);
    assert!(!watch.holds_lease(2, 47)?);

    let status = watch.readers(47)?;
    assert!(status.stopped_at.is_none());
    assert!(status.released_at.is_none());
    assert_eq!(
        status
            .reader
            .map(|reader| (reader.id, reader.seat, reader.pid, reader.heartbeat)),
        Some((1, "alpha".to_owned(), 10, 40)),
    );
    assert_eq!(status.standbys.len(), 1);
    assert_eq!(status.standbys[0].id, 2);
    assert_eq!(status.standbys[0].seat, "beta");
    Ok(())
}

#[test]
fn pre_reader_room_reports_no_lease_and_default_reader_status()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let room = root.path().join("room");
    let store = seed_room(
        &room,
        "DROP TABLE group_history;
         DROP TABLE group_record;
         DROP TABLE watch_reader;
         DROP TABLE watch_participant;
         ALTER TABLE watch_set DROP COLUMN revision;
         PRAGMA user_version = 8;",
    )?;

    let snap = store.read_compat()?;
    assert!(!snap.watch().holds_lease(1, 100)?);
    let status = snap.watch().readers(100)?;
    assert!(status.reader.is_none());
    assert!(status.standbys.is_empty());
    assert!(status.stopped_at.is_none());
    assert!(status.released_at.is_none());
    Ok(())
}
