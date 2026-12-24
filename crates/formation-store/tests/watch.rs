//! Exercise the legacy room watch reader at the public store boundary.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files; production code reaches files through cw_fs"
)]

use cw_sqlite::rusqlite::Connection;
use formation_store::Store;
use formation_store::contract::WatchState;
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
