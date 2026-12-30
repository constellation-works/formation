//! Exercise the shipped unversioned SQLite format at the public store boundary.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up and reads back fixture files; production code uses cw_fs"
)]

use cw_sqlite::rusqlite::Connection;
use formation_store::contract::{AuditEvent, AuditInput, AuditStatus, DeliveryState};
use formation_store::{LogQuery, SessionId, Store};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const LEGACY_ROOM_SQL: &str = include_str!("legacy_room.sql");

/// 32 dummy steps modeling a pre-change binary (schema version 32 before versioned groups).
const PRE_CHANGE_SCHEMA_STEPS: &[cw_sqlite::Step] = &[cw_sqlite::Step::sql("SELECT 1;"); 32];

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

fn rewind_room(
    root: &Path,
    rewind: impl FnOnce(&Connection) -> cw_sqlite::rusqlite::Result<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = root.join("inbox.sqlite3");
    let conn = Connection::open(&path)?;
    rewind(&conn)?;
    drop(conn);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

fn drop_hook_state(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    connection.execute_batch(
        "DROP TABLE room_request;
         DROP TABLE hook_waiter;
         ALTER TABLE watch_handover DROP COLUMN absent_reads;
         DROP TABLE watch_notice;
         ALTER TABLE messages DROP COLUMN watch_name;
         ALTER TABLE messages DROP COLUMN watch_added_by;
         ALTER TABLE seats DROP COLUMN wake_requested;
         ALTER TABLE seats DROP COLUMN hook_busy;
         ALTER TABLE seats DROP COLUMN hook_provider;",
    )
}

/// Undo the versioned-group step, so the file matches release 32's schema.
fn drop_groups(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    connection.execute_batch(
        "DROP TABLE group_history;
         DROP TABLE group_record;",
    )
}

/// Undo the procedure and roster-seat-workspace steps, so the file matches release 28's schema.
fn drop_procedures(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_groups(connection)?;
    connection.execute_batch(
        "DROP TABLE procedure_handoff;
         DROP TABLE procedure_attempt;
         DROP TABLE procedure_phase_run;
         DROP TABLE seat_incarnation;
         DROP TABLE procedure_binding;
         DROP TABLE procedure_step;
         DROP TABLE procedure_step_def;
         DROP TABLE procedure_catalog;
         DROP TABLE roster_seat_workspace;",
    )
}

/// Undo the request-binds step, so the file matches release 27's schema.
fn drop_request_binds(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_procedures(connection)?;
    connection.execute_batch("ALTER TABLE room_request DROP COLUMN binds;")
}

/// Undo the seat-card step, so the file matches release 26's schema.
fn drop_cards(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_request_binds(connection)?;
    connection.execute_batch(
        "DROP TABLE seat_card_line;
         DROP TABLE seat_card;
         DROP TABLE roster_workspace;
         DROP TABLE roster_route;
         ALTER TABLE roster_application DROP COLUMN house_rules;
         ALTER TABLE roster_application DROP COLUMN skill;
         ALTER TABLE roster_application DROP COLUMN version;
         ALTER TABLE roster_seat DROP COLUMN crew;",
    )
}

/// Undo the rule-catalog step, so the file matches release 25's schema.
fn drop_rules(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_cards(connection)?;
    connection.execute_batch(
        "DROP TABLE room_rule;
         DROP TABLE room_house_subject;",
    )
}

/// Undo the request-mail step, so the file matches release 22's schema.
fn drop_request_mail(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_rules(connection)?;
    connection.execute_batch(
        "ALTER TABLE messages DROP COLUMN reply_to;
         ALTER TABLE messages DROP COLUMN request_id;",
    )
}

/// Undo the house grants step, so the file matches release 21's schema.
fn drop_house(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_request_mail(connection)?;
    connection.execute_batch(
        "DROP TABLE room_house_catalog;
         ALTER TABLE room_grant DROP COLUMN origin;",
    )
}

/// Undo the admiral steps, so the file matches release 19's schema.
fn drop_admiral(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_house(connection)?;
    connection.execute_batch(
        "ALTER TABLE messages DROP COLUMN terminal;
         DELETE FROM seats WHERE name = 'admiral';",
    )
}

fn drop_roster_details(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
    drop_admiral(connection)?;
    connection.execute_batch(
        "DROP TABLE room_close;
         DROP TABLE roster_application;
         ALTER TABLE roster_seat DROP COLUMN model;
         ALTER TABLE roster_seat DROP COLUMN effort;
         ALTER TABLE roster_seat DROP COLUMN record;",
    )
}

#[test]
fn a_pre_input_audit_event_remains_readable() -> Result<(), serde_json::Error> {
    let fixture = r#"{
        "at": "2026-11-27T12:00:00Z",
        "actor": "operator",
        "command": "mail join",
        "status": "success",
        "target": "captain",
        "error_code": null,
        "duration_ms": 3
    }"#;
    let event: AuditEvent = serde_json::from_str(fixture)?;
    assert_eq!(event.command, "mail join");
    assert_eq!(event.actor.as_deref(), Some("operator"));
    assert_eq!(event.status, AuditStatus::Success);
    assert_eq!(event.target.as_deref(), Some("captain"));
    assert_eq!(event.inputs, None);
    assert_eq!(
        serde_json::to_value(event)?,
        serde_json::from_str::<serde_json::Value>(fixture)?
    );
    Ok(())
}

#[test]
fn unversioned_room_read_requires_private_mode_and_exposes_seats_and_pending_mail()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let path = root.path().join("inbox.sqlite3");
    let old = cw_sqlite::rusqlite::Connection::open(&path)?;
    old.execute_batch(
        "PRAGMA journal_mode = WAL;
        CREATE TABLE seats(
            name TEXT PRIMARY KEY,
            identity BLOB UNIQUE NOT NULL,
            seen INTEGER NOT NULL
        );
        CREATE TABLE messages(
            receipt INTEGER PRIMARY KEY,
            sender TEXT NOT NULL,
            recipient TEXT NOT NULL,
            id TEXT NOT NULL,
            body TEXT NOT NULL,
            ack INTEGER NOT NULL DEFAULT 0,
            UNIQUE(sender, id)
        );
        CREATE INDEX unread ON messages(recipient,ack,receipt);
        INSERT INTO seats VALUES('captain',x'01',100);
        INSERT INTO seats VALUES('chief',x'02',100);
        INSERT INTO messages VALUES(17,'chief','captain','first','retained',0);",
    )?;
    drop(old);

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    assert!(Store::open(root.path()).is_err());

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let store = Store::open(root.path())?;
    let snapshot = store.read_compat()?;
    assert_eq!(snapshot.seats().names()?, ["captain", "chief"]);
    assert_eq!(snapshot.first_join()?, None);

    let pending = snapshot.messages().unread("captain")?;
    assert_eq!(pending.len(), 1);
    assert_eq!(
        (
            pending[0].receipt,
            pending[0].sender.as_str(),
            pending[0].id.as_str(),
            pending[0].body.as_str(),
        ),
        (17, "chief", "first", "retained")
    );
    assert_eq!(pending[0].sent, None);
    Ok(())
}

/// A cleanly closed room has no write-ahead log and is opened as immutable, where SQLite follows
/// no symbolic link, so a linked ancestor (as `/var` is on macOS) has to be resolved first.
#[test]
fn a_clean_closed_room_reads_through_a_linked_ancestor() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let real = root.path().join("real");
    let _ = seed_room(
        &real.join("room"),
        "INSERT INTO seats (name, session_id, seen) VALUES ('captain', NULL, 0);",
    )?;
    let alias = root.path().join("alias");
    std::os::unix::fs::symlink(&real, &alias)?;
    assert!(!real.join("room/inbox.sqlite3-wal").exists());

    let snapshot = Store::open(&alias.join("room"))?.read_compat()?;
    assert_eq!(snapshot.seats().names()?, ["admiral", "captain"]);
    Ok(())
}

#[test]
fn new_room_tables_have_singular_names() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let _ = seed_room(root.path(), "")?;

    let connection = cw_sqlite::rusqlite::Connection::open(root.path().join("inbox.sqlite3"))?;
    let mut tables = connection.prepare(
        "SELECT name FROM sqlite_schema
          WHERE type = 'table' AND name NOT GLOB 'sqlite_*'",
    )?;

    for name in tables.query_map([], |row| row.get::<_, String>(0))? {
        let name = name?;
        let legacy_name = matches!(name.as_str(), "seats" | "messages");
        assert!(
            legacy_name || !name.ends_with('s'),
            "plural room table: {name}"
        );
    }
    Ok(())
}

#[test]
fn new_home_tables_have_singular_names_and_keep_room_schema_unchanged()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::HOME_DB_FILENAME;

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    home.write(|_| Ok(()))?;

    let home_conn = Connection::open(root.path().join("home").join(HOME_DB_FILENAME))?;
    assert_eq!(
        home_conn.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        17
    );
    let mut home_tables = home_conn.prepare(
        "SELECT name FROM sqlite_schema
          WHERE type = 'table' AND name NOT GLOB 'sqlite_*'
          ORDER BY name ASC",
    )?;
    let names = home_tables
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        names,
        vec![
            "group_artifact",
            "group_audit",
            "group_duty_event",
            "group_duty_snapshot",
            "group_grant",
            "group_handoff_archive",
            "group_handoff_draft",
            "group_history",
            "group_hook_waiter",
            "group_house_catalog",
            "group_house_subject",
            "group_import",
            "group_message",
            "group_mode",
            "group_plan",
            "group_predecessor",
            "group_record",
            "group_request",
            "group_roster_application",
            "group_roster_route",
            "group_roster_seat",
            "group_roster_seat_workspace",
            "group_roster_workspace",
            "group_rule",
            "group_seat",
            "group_seat_card",
            "group_seat_card_line",
            "group_seat_history",
            "group_seat_start",
            "group_sequence",
            "group_session_route",
            "group_transfer",
            "group_unit",
            "group_unit_private",
            "group_watch_failure",
            "group_watch_handover",
            "group_watch_notice",
            "group_watch_participant",
            "group_watch_reader",
            "group_watch_set",
            "home_store",
            "opening_attempt",
        ]
    );
    for name in &names {
        assert!(!name.ends_with('s'), "plural home table: {name}");
    }

    // Room schema fixture remains at version 33 untouched.
    let room_root = root.path().join("room");
    let _ = seed_room(&room_root, "")?;
    let room_conn = Connection::open(room_root.join("inbox.sqlite3"))?;
    assert_eq!(
        room_conn.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        33
    );
    Ok(())
}

#[test]
fn upgrade_v1_home_database_preserves_groups_and_enables_coordination_tables()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v1");
    std::fs::create_dir(&home_dir)?;
    std::fs::set_permissions(&home_dir, std::fs::Permissions::from_mode(0o700))?;
    let db_path = home_dir.join(HOME_DB_FILENAME);

    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE home_store(
             singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
             format_version INTEGER NOT NULL CHECK(format_version >= 1)
         ) STRICT;
         INSERT INTO home_store(singleton, format_version) VALUES (1, 1);
         CREATE TABLE group_record(
             group_id TEXT PRIMARY KEY,
             id_origin TEXT NOT NULL CHECK(id_origin IN ('scribe', 'local')),
             format_version INTEGER NOT NULL CHECK(format_version >= 2),
             revision INTEGER NOT NULL CHECK(revision >= 1),
             opening_attempt TEXT NOT NULL UNIQUE,
             lifecycle TEXT NOT NULL CHECK(lifecycle IN ('active', 'suspended', 'closed')),
             title TEXT,
             opened_at INTEGER NOT NULL,
             opened_by TEXT,
             updated_at INTEGER NOT NULL,
             updated_by TEXT,
             suspended_at INTEGER,
             suspended_by TEXT,
             suspended_reason TEXT,
             closed_at INTEGER,
             closed_by TEXT,
             close_kind TEXT CHECK(close_kind IS NULL OR close_kind IN ('verified', 'incomplete')),
             close_reason TEXT,
             close_successors TEXT NOT NULL DEFAULT '[]'
         ) STRICT;
         CREATE TABLE opening_attempt(
             attempt_id TEXT PRIMARY KEY,
             group_id TEXT NOT NULL UNIQUE REFERENCES group_record(group_id),
             id_origin TEXT NOT NULL CHECK(id_origin IN ('scribe', 'local')),
             format_version INTEGER NOT NULL CHECK(format_version >= 2),
             title TEXT,
             reason TEXT NOT NULL,
             affected_ids TEXT NOT NULL DEFAULT '[]',
             evidence_refs TEXT NOT NULL DEFAULT '[]',
             opened_at INTEGER NOT NULL,
             opened_by TEXT
         ) STRICT;
         CREATE TABLE group_history(
             group_id TEXT NOT NULL REFERENCES group_record(group_id),
             revision INTEGER NOT NULL CHECK(revision >= 1),
             kind TEXT NOT NULL
                 CHECK(kind IN ('open', 'update', 'apply', 'suspend', 'resume', 'close')),
             at INTEGER NOT NULL,
             actor TEXT,
             reason TEXT NOT NULL,
             affected_ids TEXT NOT NULL DEFAULT '[]',
             evidence_refs TEXT NOT NULL DEFAULT '[]',
             PRIMARY KEY (group_id, revision)
         ) STRICT;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle,
             title, opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v1', 'scribe', 2, 1, 'attempt-v1', 'active',
             'carried from v1', 100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason,
             affected_ids, evidence_refs, opened_at, opened_by
         ) VALUES (
             'attempt-v1', 'g-v1', 'scribe', 2, 'carried from v1', 'v1 open',
             '[]', '[]', 100, '0-colonel'
         );
         INSERT INTO group_history(
             group_id, revision, kind, at, actor, reason, affected_ids, evidence_refs
         ) VALUES (
             'g-v1', 1, 'open', 100, '0-colonel', 'v1 open', '[]', '[]'
         );
         PRAGMA user_version = 1;",
    )?;
    drop(conn);
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600))?;

    let home = HomeStore::open(&home_dir)?;
    let g_v1 = GroupId::try_new("g-v1")?;
    let session = SessionId::try_new("sess-v1-upgrade")?;

    // Read against schema v1 degrades coordination views cleanly without upgrading.
    let snap = home.read()?;
    assert_eq!(
        snap.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 1,
        }
    );
    assert_eq!(snap.session_route(&session)?, None);
    let group_snap = snap.group(&g_v1)?;
    assert_eq!(group_snap.record().format_version, GROUP_FORMAT_VERSION);
    assert!(!group_snap.coordination_available());
    assert_eq!(group_snap.history()?.len(), 1);
    assert!(group_snap.handoff_drafts()?.is_empty());
    assert_eq!(group_snap.handoff_archive()?, None);
    assert!(group_snap.seats().names()?.is_empty());
    assert!(group_snap.messages().unread("captain")?.is_empty());
    assert!(group_snap.grants().active()?.is_empty());
    assert!(group_snap.requests().list()?.is_empty());
    assert!(group_snap.rules().active()?.is_empty());
    assert!(group_snap.watch().list()?.is_empty());
    assert!(group_snap.audit().list()?.is_empty());
    assert!(group_snap.artifacts().list()?.is_empty());
    assert!(snap.artifacts().list_ready()?.is_empty());
    assert!(
        !group_snap
            .hook_waiter()
            .holds_lease_for_generation("captain", 1, 1, &session, 100)?
    );
    drop(snap);

    // First write upgrades schema v1 -> v6, preserves v1 group rows and persists coordination data.
    home.write_group(&g_v1, |tx| {
        let bound = tx.seats().bind("captain", Some(&session))?;
        assert_eq!(bound.seat.generation, 1);
        let receipt = tx
            .messages()
            .insert("0-colonel", "captain", "m-1", "upgraded ok", 110)?;
        assert_eq!(receipt, 1);
        Ok(())
    })?;

    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let after_group = after.group(&g_v1)?;
    assert_eq!(
        after_group.record().title.as_deref(),
        Some("carried from v1")
    );
    assert_eq!(after_group.history()?.len(), 1);
    assert_eq!(
        after_group.seats().by_session(&session)?.as_deref(),
        Some("captain")
    );
    assert_eq!(after_group.seats().history("captain")?.len(), 1);
    assert_eq!(after_group.messages().unread("captain")?.len(), 1);
    Ok(())
}

#[test]
fn upgrade_v2_home_database_backfills_session_routes_and_seat_history()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo, SeatHistoryEvent,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v2");
    std::fs::create_dir(&home_dir)?;
    std::fs::set_permissions(&home_dir, std::fs::Permissions::from_mode(0o700))?;
    let db_path = home_dir.join(HOME_DB_FILENAME);

    // Initialize to current schema, then strip v3 tables and rewind to v2 to exercise upgrade.
    let home = HomeStore::create(&home_dir)?;
    let g_active = GroupId::try_new("g-v2-active")?;
    let g_closed = GroupId::try_new("g-v2-closed")?;
    let live_sess = SessionId::try_new("sess-v2-live")?;
    home.write(|_| Ok(()))?;
    drop(home);

    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         ALTER TABLE group_seat_start DROP COLUMN assignment_rev;
         ALTER TABLE group_seat_start DROP COLUMN expected_assignment_rev;
         DROP TABLE group_unit_private;
         DROP TABLE group_unit;
         ALTER TABLE group_roster_seat DROP COLUMN unit;
         DROP TABLE group_seat_start;
         DROP TABLE group_plan;
         DROP TABLE group_duty_snapshot;
         DROP TABLE group_artifact;
         DROP TABLE group_session_route;
         DROP TABLE group_seat_history;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v2-active', 'local', 2, 1, 'att-v2-a', 'active', 'active v2',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v2-a', 'g-v2-active', 'local', 2, 'active v2', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, closed_at, closed_by, close_kind,
             close_reason, close_successors
         ) VALUES (
             'g-v2-closed', 'local', 2, 2, 'att-v2-c', 'closed', 'closed v2',
             100, '0-colonel', 200, '0-colonel', 200, '0-colonel', 'verified', 'done', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v2-c', 'g-v2-closed', 'local', 2, 'closed v2', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_seat(group_id, name, generation, session_id, seen, retired_at)
         VALUES
             ('g-v2-active', 'captain', 2, 'sess-v2-live', 150, NULL),
             ('g-v2-active', 'retired-sgt', 3, NULL, 120, 180),
             ('g-v2-closed', 'chief', 2, NULL, 110, NULL);
         DROP TABLE group_duty_event;
         PRAGMA user_version = 2;",
    )?;
    drop(conn);
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600))?;

    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(
        before.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 2,
        }
    );
    assert_eq!(
        before
            .session_route(&live_sess)?
            .map(|seat| (seat.group_id, seat.name, seat.generation)),
        Some((g_active.clone(), "captain".to_owned(), 2))
    );
    assert!(
        before
            .group(&g_active)?
            .seats()
            .history("captain")?
            .is_empty()
    );
    drop(before);

    // First write migrates v2 -> v6 and backfills group_session_route and group_seat_history.
    home.write(|_| Ok(()))?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    assert!(after.verify_session_route(&g_active, "captain", 2, &live_sess)?);
    let captain_hist = after.group(&g_active)?.seats().history("captain")?;
    assert_eq!(captain_hist.len(), 1);
    assert_eq!(captain_hist[0].generation, 2);
    assert_eq!(captain_hist[0].event, SeatHistoryEvent::Rebind);
    assert_eq!(captain_hist[0].session_id.as_ref(), Some(&live_sess));

    let retired_hist = after.group(&g_active)?.seats().history("retired-sgt")?;
    assert_eq!(retired_hist.len(), 1);
    assert_eq!(retired_hist[0].generation, 3);
    assert_eq!(retired_hist[0].event, SeatHistoryEvent::Retire);

    let closed_hist = after.group(&g_closed)?.seats().history("chief")?;
    assert_eq!(closed_hist.len(), 1);
    assert_eq!(closed_hist[0].event, SeatHistoryEvent::GroupClose);
    Ok(())
}

#[test]
fn upgrade_v3_home_database_enables_artifacts_without_modifying_existing_groups()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        ArtifactAccess, ArtifactAuthorRequest, ArtifactOperationId, ArtifactSource,
        ArtifactVisibility, GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo,
        SaveArtifact,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v3");
    let home = HomeStore::create(&home_dir)?;
    let g_v3 = GroupId::try_new("g-v3")?;
    let sess = SessionId::try_new("sess-v3")?;
    home.write(|_| Ok(()))?;
    drop(home);

    // Strip v8 units, v6 unit column, v5 staffing and v4 group_artifact, then rewind to v3.
    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         ALTER TABLE group_seat_start DROP COLUMN assignment_rev;
         ALTER TABLE group_seat_start DROP COLUMN expected_assignment_rev;
         DROP TABLE group_unit_private;
         DROP TABLE group_unit;
         ALTER TABLE group_roster_seat DROP COLUMN unit;
         DROP TABLE group_seat_start;
         DROP TABLE group_plan;
         DROP TABLE group_duty_snapshot;
         DROP TABLE group_artifact;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v3', 'local', 2, 1, 'att-v3', 'active', 'carried from v3',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v3', 'g-v3', 'local', 2, 'carried from v3', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_seat(group_id, name, generation, session_id, seen, retired_at)
         VALUES ('g-v3', 'orbit-sgt-1', 1, 'sess-v3', 100, NULL);
         INSERT INTO group_session_route(session_id, group_id, seat, generation, bound_at)
         VALUES ('sess-v3', 'g-v3', 'orbit-sgt-1', 1, 100);
         DROP TABLE group_duty_event;
         PRAGMA user_version = 3;",
    )?;
    drop(conn);

    // Read against schema v3 degrades artifact views cleanly without migrating.
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(
        before.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 3,
        }
    );
    assert!(before.group(&g_v3)?.artifacts().list()?.is_empty());
    assert!(before.artifacts().list_ready()?.is_empty());
    assert!(!home_dir.join("groups").exists());
    drop(before);

    // Saving an artifact migrates v3 -> v5, lazily creates groups/g-v3/artifacts/ and verifies.
    let src = root.path().join("v3-evidence.log");
    std::fs::write(&src, b"upgrade evidence ok\n")?;
    let op = ArtifactOperationId::try_new("op-v3-upgrade")?;
    let saved = home.save_artifact(&SaveArtifact {
        group_id: &g_v3,
        operation_id: &op,
        source: ArtifactSource::File {
            path: &src,
            file_name: None,
            max_bytes: None,
        },
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: "orbit-sgt-1",
            occupant_generation: 1,
            session_id: Some(&sess),
        },
        visibility: ArtifactVisibility::Handoff,
        task_ref: None,
        group_revision: Some(1),
        at: 200,
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    assert_eq!(
        after.group(&g_v3)?.record().title.as_deref(),
        Some("carried from v3")
    );
    assert_eq!(after.group(&g_v3)?.artifacts().list_ready()?.len(), 1);
    drop(after);

    let verified =
        home.verify_artifact(&g_v3, &saved.record().artifact_id, ArtifactAccess::Operator)?;
    assert_eq!(verified.verified_byte_size, Some(20));
    Ok(())
}

#[test]
fn upgrade_v4_home_database_adds_staffing_without_modifying_existing_groups()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupId, GroupIdentityRequest, HOME_DB_FILENAME, HOME_FORMAT_VERSION,
        HomeStoreInfo, NewSeatStart, OpenGroup, OpeningAttempt, SeatStartState, StageOpening,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v4");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    // Strip v8 units, v6 unit column and v5 staffing tables, carry one group and rewind to v4.
    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         ALTER TABLE group_seat_start DROP COLUMN assignment_rev;
         ALTER TABLE group_seat_start DROP COLUMN expected_assignment_rev;
         DROP TABLE group_unit_private;
         DROP TABLE group_unit;
         ALTER TABLE group_roster_seat DROP COLUMN unit;
         DROP TABLE group_seat_start;
         DROP TABLE group_plan;
         DROP TABLE group_duty_snapshot;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v4', 'local', 2, 1, 'att-v4', 'active', 'carried from v4',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v4', 'g-v4', 'local', 2, 'carried from v4', 'open', '[]', '[]',
             100, '0-colonel'
         );
         DROP TABLE group_duty_event;
         PRAGMA user_version = 4;",
    )?;
    drop(conn);

    // A v4 read reports no staffing without migrating.
    let g_v4 = GroupId::try_new("g-v4")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(before.info()?.schema_version, 4);
    let carried = before.group(&g_v4)?;
    assert_eq!(carried.pinned_duty()?, None);
    assert_eq!(carried.plan()?, None);
    assert!(carried.seat_starts()?.is_empty());
    drop(carried);
    drop(before);

    // The first write migrates v4 -> v5 and stages a new group's opening exactly once.
    let g_v5 = GroupId::try_new("g-v5")?;
    let attempt = OpeningAttempt::try_new("att-v5")?;
    let stage = StageOpening {
        duty_source: "duty.toml",
        duty_digest: "sha256:aa",
        duty_text: "[duty.global]\n",
        plan_digest: "sha256:bb",
        plan: "{}",
        starts: &[NewSeatStart {
            seat: "0-colonel",
            action: "join from the opening chat",
        }],
        at: 200,
    };
    home.write(|tx| {
        let record = tx
            .groups()
            .open(&OpenGroup {
                format_version: GROUP_FORMAT_VERSION,
                opening_attempt: &attempt,
                identity: GroupIdentityRequest::Scribe(&g_v5),
                title: None,
                actor: Some("0-colonel"),
                reason: "group add",
                at: 200,
                affected_ids: &[],
                evidence_refs: &[],
            })?
            .into_record();
        let group = tx.group(&record.id)?;
        group.stage_opening(&stage)?;
        assert!(group.stage_opening(&stage).is_err());
        Ok(())
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let carried = after.group(&g_v4)?;
    assert_eq!(carried.record().title.as_deref(), Some("carried from v4"));
    assert_eq!(carried.pinned_duty()?, None);
    let opened = after.group(&g_v5)?;
    let pin = opened.pinned_duty()?.ok_or("the opening pins duties")?;
    assert_eq!(
        (pin.digest.as_str(), pin.text.as_str()),
        ("sha256:aa", "[duty.global]\n")
    );
    let plan = opened.plan()?.ok_or("the opening records its plan")?;
    assert_eq!(
        (plan.opening_digest.as_str(), plan.revision),
        ("sha256:bb", 1)
    );
    let starts = opened.seat_starts()?;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].state, SeatStartState::Planned);
    drop(opened);
    drop(carried);
    drop(after);

    // The pinned snapshot cannot be edited or removed in place.
    let conn = Connection::open(&db_path)?;
    assert!(
        conn.execute("UPDATE group_duty_snapshot SET text = 'edited'", [])
            .is_err()
    );
    assert!(conn.execute("DELETE FROM group_duty_snapshot", []).is_err());
    Ok(())
}

#[test]
fn upgrade_v5_home_database_adds_roster_unit_without_modifying_existing_groups()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{
        GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo,
    };
    use formation_store::{HomeStore, RosterSeat};

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v5");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         ALTER TABLE group_seat_start DROP COLUMN assignment_rev;
         ALTER TABLE group_seat_start DROP COLUMN expected_assignment_rev;
         DROP TABLE group_unit_private;
         DROP TABLE group_unit;
         ALTER TABLE group_roster_seat DROP COLUMN unit;
         ALTER TABLE group_seat_start DROP COLUMN token;
         ALTER TABLE group_seat_start DROP COLUMN expected_generation;
         ALTER TABLE group_seat_start DROP COLUMN session_id;
         ALTER TABLE group_seat_start DROP COLUMN host_provider;
         ALTER TABLE group_seat_start DROP COLUMN host_model;
         ALTER TABLE group_seat_start DROP COLUMN host_effort;
         ALTER TABLE group_seat_start DROP COLUMN generation;
         ALTER TABLE group_seat_start DROP COLUMN headless;
         ALTER TABLE group_seat_start DROP COLUMN reason;
         ALTER TABLE group_seat_start DROP COLUMN title;
         ALTER TABLE group_seat_start DROP COLUMN title_state;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v5', 'local', 2, 1, 'att-v5-carry', 'active', 'carried from v5',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v5-carry', 'g-v5', 'local', 2, 'carried from v5', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_roster_seat(
             group_id, name, role, workspace, reports_to, model, effort, record, crew
         ) VALUES (
             'g-v5', 'orbit-lt', 'lieutenant', 'orbit', '0-colonel', NULL, NULL, 'orbit', NULL
         );
         DROP TABLE group_duty_event;
         PRAGMA user_version = 5;",
    )?;
    drop(conn);

    // Read-only access against schema v5 reports no stored units without migrating.
    let g_v5 = GroupId::try_new("g-v5")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(before.info()?.schema_version, 5);
    assert!(before.group(&g_v5)?.roster().units()?.is_empty());
    assert_eq!(before.group(&g_v5)?.roster().seats()?.len(), 1);
    drop(before);

    // The first write migrates v5 -> v7 and stores per-seat unit metadata without altering legacy
    // card storage or existing rows.
    let seat = RosterSeat {
        name: "orbit-sgt-1".to_owned(),
        role: "sergeant".to_owned(),
        workspace: Some("orbit".to_owned()),
        workspaces: vec!["orbit".to_owned()],
        model: None,
        effort: None,
        record: Some("task-1".to_owned()),
        reports_to: Some("orbit-lt".to_owned()),
    };
    home.write_group(&g_v5, |tx| {
        tx.roster()
            .upsert_seat(&seat, Some("orbit-squad-1"), None)?;
        Ok(())
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let group = after.group(&g_v5)?;
    assert_eq!(group.roster().seats()?.len(), 2);
    let units = group.roster().units()?;
    assert_eq!(units.get("orbit-lt"), None);
    assert_eq!(
        units.get("orbit-sgt-1").map(String::as_str),
        Some("orbit-squad-1")
    );
    Ok(())
}

#[test]
fn upgrade_v6_home_database_adds_host_pickup_to_existing_starts()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        BeginSeatStart, ConfirmSeatStart, GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION,
        HomeStoreInfo, SeatStartState, SessionId,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v6");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    // Strip v8 units and v7 pickup columns, carry one group with a planned start and rewind to v6.
    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         ALTER TABLE group_seat_start DROP COLUMN assignment_rev;
         ALTER TABLE group_seat_start DROP COLUMN expected_assignment_rev;
         DROP TABLE group_unit_private;
         DROP TABLE group_unit;
         ALTER TABLE group_seat_start DROP COLUMN token;
         ALTER TABLE group_seat_start DROP COLUMN expected_generation;
         ALTER TABLE group_seat_start DROP COLUMN session_id;
         ALTER TABLE group_seat_start DROP COLUMN host_provider;
         ALTER TABLE group_seat_start DROP COLUMN host_model;
         ALTER TABLE group_seat_start DROP COLUMN host_effort;
         ALTER TABLE group_seat_start DROP COLUMN generation;
         ALTER TABLE group_seat_start DROP COLUMN headless;
         ALTER TABLE group_seat_start DROP COLUMN reason;
         ALTER TABLE group_seat_start DROP COLUMN title;
         ALTER TABLE group_seat_start DROP COLUMN title_state;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v6', 'local', 2, 1, 'att-v6', 'active', 'carried from v6',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v6', 'g-v6', 'local', 2, 'carried from v6', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_seat_start(
             group_id, seat, state, action, planned_revision, updated_at
         ) VALUES ('g-v6', 'orbit-lt', 'planned', 'join in a codex session', 1, 100);
         DROP TABLE group_duty_event;
         PRAGMA user_version = 6;",
    )?;
    drop(conn);

    // A v6 read reports the planned start with no pickup record, without migrating.
    let g_v6 = GroupId::try_new("g-v6")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(before.info()?.schema_version, 6);
    let starts = before.group(&g_v6)?.seat_starts()?;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].state, SeatStartState::Planned);
    assert_eq!(starts[0].token, None);
    assert_eq!(starts[0].session_id, None);
    drop(before);

    // The first write migrates v6 -> v7; the carried start takes a host request and binds the
    // verified session together with the seat and its generation.
    let session = SessionId::try_new("codex-orbit-lt-1")?;
    home.write_group(&g_v6, |tx| {
        tx.begin_start(&BeginSeatStart {
            seat: "orbit-lt",
            token: "token-1",
            expected_generation: 0,
            replace: false,
            supersedes: None,
            at: 200,
        })?;
        tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-lt",
            token: "token-1",
            session: &session,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 200,
        })?;
        Ok(())
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let group = after.group(&g_v6)?;
    assert_eq!(group.record().title.as_deref(), Some("carried from v6"));
    let start = group.seat_starts()?.remove(0);
    assert_eq!(start.state, SeatStartState::Online);
    assert_eq!(start.session_id.as_ref(), Some(&session));
    assert_eq!(start.host_model.as_deref(), Some("sol"));
    assert_eq!(start.generation, Some(1));
    let seat = group
        .seats()
        .get("orbit-lt")?
        .ok_or("the start binds the seat")?;
    assert_eq!(seat.session_id.as_ref(), Some(&session));
    assert_eq!(seat.generation, 1);
    assert_eq!(
        after.session_route(&session)?.map(|bound| bound.name),
        Some("orbit-lt".to_owned())
    );
    Ok(())
}

#[test]
fn upgrade_v7_home_database_adds_units_and_privates() -> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::roster::{PlatoonMode, UnitKind};
    use formation_store::contract::{
        GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo, NewGroupUnit,
        NewGroupUnitPrivate, PrivateStatus, RetireGroupUnit,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v7");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    // Strip the v8 unit tables, carry one group and rewind to v7.
    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         ALTER TABLE group_seat_start DROP COLUMN assignment_rev;
         ALTER TABLE group_seat_start DROP COLUMN expected_assignment_rev;
         DROP TABLE group_unit_private;
         DROP TABLE group_unit;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v7', 'local', 2, 1, 'att-v7', 'active', 'carried from v7',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v7', 'g-v7', 'local', 2, 'carried from v7', 'open', '[]', '[]',
             100, '0-colonel'
         );
         DROP TABLE group_duty_event;
         PRAGMA user_version = 7;",
    )?;
    drop(conn);

    // A v7 read reports empty units and privates without migrating.
    let g_v7 = GroupId::try_new("g-v7")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(before.info()?.schema_version, 7);
    assert!(before.group(&g_v7)?.units()?.is_empty());
    assert!(before.group(&g_v7)?.unit_privates(None)?.is_empty());
    drop(before);

    // The first write migrates v7 -> v8 and stores units, privates and confirmed retirement.
    let scopes = vec!["crates/ui".to_owned()];
    let evidence = vec!["ci-green-1".to_owned()];
    home.write_group(&g_v7, |tx| {
        tx.insert_unit(&NewGroupUnit {
            unit_id: "orbit",
            kind: UnitKind::Platoon,
            parent_id: Some("hq"),
            commander_seat: Some("orbit-lt"),
            repo: Some("orbit"),
            provider: Some("codex"),
            mode: Some(PlatoonMode::Attack),
            scopes: &[],
            worktree: None,
            reason: Some("open platoon"),
            exit_condition: None,
            via_seat: Some("0-colonel"),
            request_id: None,
            temporary: false,
            created_at: 200,
            created_by: Some("0-colonel"),
        })?;
        tx.insert_unit(&NewGroupUnit {
            unit_id: "dashboard",
            kind: UnitKind::Squad,
            parent_id: Some("orbit"),
            commander_seat: Some("orbit-sgt-2"),
            repo: Some("orbit"),
            provider: Some("codex"),
            mode: None,
            scopes: &scopes,
            worktree: Some("wt-dashboard"),
            reason: Some("reinforce dashboard"),
            exit_condition: Some("dashboard merged"),
            via_seat: Some("0-colonel"),
            request_id: Some("req-1"),
            temporary: false,
            created_at: 210,
            created_by: Some("0-colonel"),
        })?;
        tx.insert_unit_private(&NewGroupUnitPrivate {
            private_id: "helper-1",
            squad_id: "dashboard",
            platoon_id: "orbit",
            reports_to: "orbit-sgt-2",
            provider: "codex",
            model: None,
            effort: None,
            created_at: 210,
        })?;
        let reconciled = tx.retire_unit(&RetireGroupUnit {
            unit_id: "dashboard",
            retired_at: 250,
            retired_by: "0-colonel",
            retire_reason: Some("done"),
            pickup_claims: "all claims closed",
            pickup_evidence: &evidence,
            pickup_worktree: "removed after verify",
            pickup_helper_results: "helper-1 diff merged and tested",
            pickup_owner: "orbit-lt",
        })?;
        assert_eq!(reconciled, vec!["helper-1".to_owned()]);
        Ok(())
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let group = after.group(&g_v7)?;
    assert_eq!(group.record().title.as_deref(), Some("carried from v7"));
    let dashboard = group
        .unit("dashboard")?
        .ok_or("dashboard unit should persist")?;
    assert_eq!(dashboard.retired_at, Some(250));
    assert_eq!(dashboard.pickup_owner.as_deref(), Some("orbit-lt"));
    assert_eq!(dashboard.pickup_evidence, evidence);
    let helpers = group.unit_privates(Some("dashboard"))?;
    assert_eq!(helpers.len(), 1);
    assert_eq!(helpers[0].status, PrivateStatus::Reconciled);
    assert_eq!(
        helpers[0].result_summary.as_deref(),
        Some("helper-1 diff merged and tested")
    );
    Ok(())
}

#[test]
fn upgrade_v8_home_database_adds_pickup_assignment_fence() -> Result<(), Box<dyn std::error::Error>>
{
    use formation_store::HomeStore;
    use formation_store::contract::{
        BeginSeatStart, ConfirmSeatStart, GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION,
        HomeStoreInfo, SeatStartState, SessionId,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v8");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    // Strip the v9 assignment fence columns, carry one starting seat and rewind to v8.
    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         ALTER TABLE group_seat_start DROP COLUMN assignment_rev;
         ALTER TABLE group_seat_start DROP COLUMN expected_assignment_rev;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v8', 'local', 2, 1, 'att-v8', 'active', 'carried from v8',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v8', 'g-v8', 'local', 2, 'carried from v8', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_seat_start(
             group_id, seat, state, action, planned_revision, updated_at, token, expected_generation
         ) VALUES ('g-v8', 'orbit-lt', 'starting', 'join in a codex session', 1, 100, 't-1', 0);
         DROP TABLE group_duty_event;
         PRAGMA user_version = 8;",
    )?;
    drop(conn);

    // A v8 read succeeds without migrating and still exposes the starting row.
    let g_v8 = GroupId::try_new("g-v8")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(before.info()?.schema_version, 8);
    let starts = before.group(&g_v8)?.seat_starts()?;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].state, SeatStartState::Starting);
    assert_eq!(starts[0].token.as_deref(), Some("t-1"));
    drop(before);

    // Migrating v8 -> v9 fences an in-flight request once its assignment revision advances.
    let session = SessionId::try_new("codex-orbit-lt-1")?;
    home.write_group(&g_v8, |tx| {
        assert!(tx.seat_start_assignment_current("orbit-lt")?);
        tx.invalidate_start_assignments(&["orbit-lt".to_owned()])?;
        assert!(!tx.seat_start_assignment_current("orbit-lt")?);
        let err = tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-lt",
            token: "t-1",
            session: &session,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 200,
        });
        match err {
            Err(error) => assert_eq!(error.code(), "stale_seat_start"),
            Ok(_) => {
                return Err(cw_base::Error::new(
                    cw_base::Kind::Refused,
                    "unexpected_confirm",
                    std::io::Error::other("expected stale_seat_start after assignment change"),
                ));
            }
        }
        // A new request that supersedes the fenced one snapshots the bumped revision and can
        // then confirm cleanly.
        tx.begin_start(&BeginSeatStart {
            seat: "orbit-lt",
            token: "t-2",
            expected_generation: 0,
            replace: false,
            supersedes: Some("t-1"),
            at: 210,
        })?;
        assert!(tx.seat_start_assignment_current("orbit-lt")?);
        tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-lt",
            token: "t-2",
            session: &session,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 210,
        })?;
        Ok(())
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let group = after.group(&g_v8)?;
    let start = group.seat_starts()?.remove(0);
    assert_eq!(start.state, SeatStartState::Online);
    assert_eq!(start.session_id.as_ref(), Some(&session));
    Ok(())
}

#[test]
fn upgrade_v9_home_database_persists_pickup_replacement_intent()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        BeginSeatStart, ConfirmSeatStart, GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION,
        HomeStoreInfo, SeatStartState, SessionId,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v9");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    // Strip the v10 replacement-intent column, carry one online seat and rewind to v9.
    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v9', 'local', 2, 1, 'att-v9', 'active', 'carried from v9',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v9', 'g-v9', 'local', 2, 'carried from v9', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_seat(group_id, name, generation, session_id, seen, retired_at)
         VALUES ('g-v9', 'orbit-lt', 1, 'codex-orbit-lt-1', 100, NULL);
         INSERT INTO group_session_route(session_id, group_id, seat, generation, bound_at)
         VALUES ('codex-orbit-lt-1', 'g-v9', 'orbit-lt', 1, 100);
         INSERT INTO group_seat_start(
             group_id, seat, state, action, planned_revision, updated_at, token,
             expected_generation, session_id, host_provider, generation
         ) VALUES (
             'g-v9', 'orbit-lt', 'online', 'join in a codex session', 1, 100, 't-1',
             0, 'codex-orbit-lt-1', 'codex', 1
         );
         DROP TABLE group_duty_event;
         PRAGMA user_version = 9;",
    )?;
    drop(conn);

    // A v9 read succeeds without migrating and defaults `replacing` to false.
    let g_v9 = GroupId::try_new("g-v9")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(before.info()?.schema_version, 9);
    let starts = before.group(&g_v9)?.seat_starts()?;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].state, SeatStartState::Online);
    assert!(!starts[0].replacing);
    drop(before);

    // Writing migrates v9 -> v10, refuses a plain start over a verified online seat, persists
    // replacement intent on `begin_start`, rejects confirming the incumbent and completes with
    // a distinct successor.
    let incumbent = SessionId::try_new("codex-orbit-lt-1")?;
    let successor = SessionId::try_new("codex-orbit-lt-2")?;
    home.write_group(&g_v9, |tx| {
        let already_online = tx.begin_start(&BeginSeatStart {
            seat: "orbit-lt",
            token: "t-plain",
            expected_generation: 1,
            replace: false,
            supersedes: None,
            at: 190,
        });
        match already_online {
            Err(error) => assert_eq!(error.code(), "stale_seat_start"),
            Ok(_) => {
                return Err(cw_base::Error::new(
                    cw_base::Kind::Refused,
                    "unexpected_begin",
                    std::io::Error::other("expected stale_seat_start on verified online seat"),
                ));
            }
        }
        let started = tx.begin_start(&BeginSeatStart {
            seat: "orbit-lt",
            token: "t-replace",
            expected_generation: 1,
            replace: true,
            supersedes: None,
            at: 200,
        })?;
        assert!(started.replacing);
        let err = tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-lt",
            token: "t-replace",
            session: &incumbent,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 210,
        });
        match err {
            Err(error) => assert_eq!(error.code(), "replacement_not_distinct"),
            Ok(_) => {
                return Err(cw_base::Error::new(
                    cw_base::Kind::Refused,
                    "unexpected_confirm",
                    std::io::Error::other("expected replacement_not_distinct for incumbent"),
                ));
            }
        }
        let bound = tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-lt",
            token: "t-replace",
            session: &successor,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 220,
        })?;
        assert_eq!(bound.seat.generation, 2);
        assert_eq!(bound.replaced_session.as_deref(), Some("codex-orbit-lt-1"));
        Ok(())
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let group = after.group(&g_v9)?;
    let start = group.seat_starts()?.remove(0);
    assert_eq!(start.state, SeatStartState::Online);
    assert!(!start.replacing);
    assert_eq!(start.session_id.as_ref(), Some(&successor));
    assert_eq!(start.generation, Some(2));
    Ok(())
}

#[test]
fn upgrade_v9_home_database_protects_pending_replacement_against_incumbent()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        ConfirmSeatStart, GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo,
        SeatStartState, SessionId,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v9-pending");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    // Strip the v10 replacement-intent column and rewind to v9 with three rows:
    // - orbit-lt: tokenized in-flight replacement on an online incumbent (ambiguous in v9)
    // - orbit-sgt-1: tokenized in-flight initial start with expected_generation = 0
    // - orbit-sgt-2: settled online row
    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v9-pend', 'local', 2, 1, 'att-v9-pend', 'active', 'pending v9',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v9-pend', 'g-v9-pend', 'local', 2, 'pending v9', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_seat(group_id, name, generation, session_id, seen, retired_at)
         VALUES
             ('g-v9-pend', 'orbit-lt', 1, 'codex-orbit-lt-1', 100, NULL),
             ('g-v9-pend', 'orbit-sgt-2', 1, 'codex-orbit-sgt-2', 100, NULL);
         INSERT INTO group_session_route(session_id, group_id, seat, generation, bound_at)
         VALUES
             ('codex-orbit-lt-1', 'g-v9-pend', 'orbit-lt', 1, 100),
             ('codex-orbit-sgt-2', 'g-v9-pend', 'orbit-sgt-2', 1, 100);
         INSERT INTO group_seat_start(
             group_id, seat, state, action, planned_revision, updated_at, token,
             expected_generation, session_id, host_provider, generation
         ) VALUES
             ('g-v9-pend', 'orbit-lt', 'starting', 'join', 1, 120, 't-ambig',
              1, 'codex-orbit-lt-1', 'codex', 1),
             ('g-v9-pend', 'orbit-sgt-1', 'starting', 'join', 1, 120, 't-fresh',
              0, NULL, NULL, NULL),
             ('g-v9-pend', 'orbit-sgt-2', 'online', 'join', 1, 100, 't-done',
              0, 'codex-orbit-sgt-2', 'codex', 1);
         DROP TABLE group_duty_event;
         PRAGMA user_version = 9;",
    )?;
    drop(conn);

    // Pre-v10 reads do not migrate and conservatively flag only the occupied in-flight start.
    let group_id = GroupId::try_new("g-v9-pend")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(before.info()?.schema_version, 9);
    let starts = before.group(&group_id)?.seat_starts()?;
    assert_eq!(starts.len(), 3);
    assert!(starts[0].replacing);
    assert_eq!(
        starts[0].reason.as_deref(),
        Some("replacement_intent_unknown")
    );
    assert!(!starts[1].replacing);
    assert_eq!(starts[1].reason, None);
    assert!(!starts[2].replacing);
    assert_eq!(starts[2].reason, None);
    drop(before);

    // Upgrading v9 -> v10 persists the conservative flag and rejects confirming the incumbent
    // while leaving the pending request and incumbent untouched; non-replacement and distinct
    // successor confirmations succeed and clear the marker.
    let incumbent = SessionId::try_new("codex-orbit-lt-1")?;
    let successor = SessionId::try_new("codex-orbit-lt-2")?;
    let fresh = SessionId::try_new("codex-orbit-sgt-1")?;
    home.write_group(&group_id, |tx| {
        let missing = |what: &'static str| {
            cw_base::Error::new(
                cw_base::Kind::Refused,
                "missing_row",
                std::io::Error::other(what),
            )
        };
        let ambig = tx
            .seat_start("orbit-lt")?
            .ok_or_else(|| missing("missing orbit-lt start"))?;
        assert_eq!(ambig.state, SeatStartState::Starting);
        assert!(ambig.replacing);
        assert_eq!(ambig.reason.as_deref(), Some("replacement_intent_unknown"));

        let err = tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-lt",
            token: "t-ambig",
            session: &incumbent,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 200,
        });
        match err {
            Err(error) => assert_eq!(error.code(), "replacement_not_distinct"),
            Ok(_) => {
                return Err(cw_base::Error::new(
                    cw_base::Kind::Refused,
                    "unexpected_confirm",
                    std::io::Error::other("expected replacement_not_distinct for incumbent"),
                ));
            }
        }
        let still_pending = tx
            .seat_start("orbit-lt")?
            .ok_or_else(|| missing("missing orbit-lt start"))?;
        assert_eq!(still_pending.state, SeatStartState::Starting);
        assert_eq!(still_pending.token.as_deref(), Some("t-ambig"));
        assert!(still_pending.replacing);
        assert_eq!(
            still_pending.reason.as_deref(),
            Some("replacement_intent_unknown")
        );
        let seat = tx
            .seats()
            .get("orbit-lt")?
            .ok_or_else(|| missing("missing orbit-lt seat"))?;
        assert_eq!(seat.session_id.as_ref(), Some(&incumbent));
        assert_eq!(seat.generation, 1);

        let fresh_bound = tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-sgt-1",
            token: "t-fresh",
            session: &fresh,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 210,
        })?;
        assert_eq!(fresh_bound.seat.generation, 1);

        let replaced = tx.confirm_start(&ConfirmSeatStart {
            seat: "orbit-lt",
            token: "t-ambig",
            session: &successor,
            provider: "codex",
            model: Some("sol"),
            effort: Some("high"),
            headless: false,
            at: 220,
        })?;
        assert_eq!(replaced.seat.generation, 2);
        assert_eq!(
            replaced.replaced_session.as_deref(),
            Some("codex-orbit-lt-1")
        );
        Ok(())
    })?;

    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let starts = after.group(&group_id)?.seat_starts()?;
    assert_eq!(starts[0].state, SeatStartState::Online);
    assert!(!starts[0].replacing);
    assert_eq!(starts[0].reason, None);
    assert_eq!(starts[0].session_id.as_ref(), Some(&successor));
    assert_eq!(starts[0].generation, Some(2));
    assert_eq!(starts[1].state, SeatStartState::Online);
    assert!(!starts[1].replacing);
    assert_eq!(starts[1].reason, None);
    assert_eq!(starts[1].session_id.as_ref(), Some(&fresh));
    assert_eq!(starts[2].state, SeatStartState::Online);
    assert!(!starts[2].replacing);
    assert_eq!(starts[2].reason, None);
    Ok(())
}

#[test]
fn upgrade_v16_home_database_preserves_prior_seat_seen_in_history()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::HomeStore;
    use formation_store::contract::{
        GroupId, HOME_DB_FILENAME, HOME_FORMAT_VERSION, HomeStoreInfo, SeatHistoryEvent,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home-v16");
    let home = HomeStore::create(&home_dir)?;
    home.write(|_| Ok(()))?;
    drop(home);

    let db_path = home_dir.join(HOME_DB_FILENAME);
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         INSERT INTO group_record(
             group_id, id_origin, format_version, revision, opening_attempt, lifecycle, title,
             opened_at, opened_by, updated_at, updated_by, close_successors
         ) VALUES (
             'g-v16', 'local', 2, 1, 'att-v16', 'active', 'carried from v16',
             100, '0-colonel', 100, '0-colonel', '[]'
         );
         INSERT INTO opening_attempt(
             attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
             evidence_refs, opened_at, opened_by
         ) VALUES (
             'att-v16', 'g-v16', 'local', 2, 'carried from v16', 'open', '[]', '[]',
             100, '0-colonel'
         );
         INSERT INTO group_seat(group_id, name, generation, session_id, seen, retired_at)
         VALUES
             ('g-v16', '0-colonel', 1, 'sess-v16-1', 500, NULL),
             ('g-v16', 'orbit-lt', 3, 'sess-v16-2', 200, NULL);
         INSERT INTO group_session_route(session_id, group_id, seat, generation, bound_at)
         VALUES
             ('sess-v16-1', 'g-v16', '0-colonel', 1, 100),
             ('sess-v16-2', 'g-v16', 'orbit-lt', 3, 150);
         INSERT INTO group_seat_history(
             group_id, seat, generation, event, session_id, replaced_session_id, at
         ) VALUES
             ('g-v16', '0-colonel', 1, 'join', 'sess-v16-1', NULL, 100),
             ('g-v16', 'orbit-lt', 1, 'join', 'sess-v16-2', NULL, 100),
             ('g-v16', 'orbit-lt', 2, 'transfer_out', NULL, 'sess-v16-2', 125),
             ('g-v16', 'orbit-lt', 3, 'transfer_in', 'sess-v16-2', NULL, 150);
         PRAGMA user_version = 16;",
    )?;
    drop(conn);

    // Pre-v17 reads stay read-only without migrating and derive last_seen from group_seat.seen.
    let group_id = GroupId::try_new("g-v16")?;
    let home = HomeStore::open(&home_dir)?;
    let before = home.read()?;
    assert_eq!(
        before.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 16,
        }
    );
    assert_eq!(before.group(&group_id)?.seats().last_seen()?, Some(500));
    drop(before);

    // Rebinding upgrades v16 -> v17, resets the seat's current seen to 0, and preserves 500.
    let replacement = SessionId::try_new("sess-v16-3")?;
    home.write_group(&group_id, |tx| {
        let bound = tx.seats().bind_at("0-colonel", Some(&replacement), 600)?;
        assert_eq!(bound.seat.seen, 0);
        assert_eq!(bound.seat.generation, 2);
        Ok(())
    })?;
    let after = home.read()?;
    assert_eq!(
        after.info()?,
        HomeStoreInfo {
            format_version: HOME_FORMAT_VERSION,
            schema_version: 17,
        }
    );
    let group = after.group(&group_id)?;
    let colonel = group
        .seats()
        .get("0-colonel")?
        .ok_or("missing 0-colonel after upgrade")?;
    assert_eq!(colonel.seen, 0);
    assert_eq!(group.seats().last_seen()?, Some(500));
    assert_eq!(
        group
            .seats()
            .history("orbit-lt")?
            .iter()
            .map(|entry| entry.event)
            .collect::<Vec<_>>(),
        vec![
            SeatHistoryEvent::Join,
            SeatHistoryEvent::TransferOut,
            SeatHistoryEvent::TransferIn,
        ]
    );
    Ok(())
}

#[test]
fn a_version_seven_room_reads_empty_watch_list_and_retains_unread_mail()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen) VALUES ('captain', NULL, 0), ('chief', NULL, 0);
         INSERT INTO messages (sender, recipient, id, body, sent)
         VALUES ('chief', 'captain', 'first', 'retained', 100);
         INSERT INTO watch_handover (seat, probe, fingerprint, handed_at)
         VALUES ('captain', 'ci', 'fp-1', 100);",
    )?;

    // Rewind the room to the schema before the watch set, as an earlier build left it.
    rewind_room(root.path(), |connection| {
        drop_roster_details(connection)?;
        drop_hook_state(connection)?;
        connection.execute_batch(
            "DROP TABLE watch_reader; DROP TABLE watch_participant;
             DROP TABLE watch_set; PRAGMA user_version = 7;",
        )
    })?;

    let snapshot = store.read_compat()?;
    assert!(snapshot.watch().list()?.is_empty());
    let pending = snapshot.messages().unread("captain")?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].body, "retained");
    Ok(())
}

#[test]
fn a_version_eight_room_reads_watch_rows_with_no_reader_without_migrating()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO watch_set
            (recipient, name, command, cwd, every, state, added_by, added_at, revision)
         VALUES ('captain', 'ci', 'true', '/', 120, 'on', 'captain', 100, 1);",
    )?;

    rewind_room(root.path(), |connection| {
        drop_roster_details(connection)?;
        drop_hook_state(connection)?;
        connection.execute_batch(
            "DROP TABLE watch_reader; DROP TABLE watch_participant;
             ALTER TABLE watch_set DROP COLUMN revision; PRAGMA user_version = 8;",
        )
    })?;

    let snapshot = store.read_compat()?;
    assert_eq!(snapshot.watch().list()?[0].command, "true");
    assert!(snapshot.watch().readers(100)?.reader.is_none());
    drop(snapshot);
    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    assert_eq!(
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        8
    );
    Ok(())
}

#[test]
fn a_version_nine_room_reads_session_binding_and_unread_mail()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let session = SessionId::try_new("receiver")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen)
         VALUES ('captain', 'receiver', 0), ('chief', NULL, 0);
         INSERT INTO messages (receipt, sender, recipient, id, body, sent)
         VALUES (1, 'chief', 'captain', 'first', 'retained', 100);",
    )?;
    rewind_room(root.path(), |connection| {
        drop_roster_details(connection)?;
        drop_hook_state(connection)?;
        connection.execute_batch("PRAGMA user_version = 9;")
    })?;

    let snapshot = store.read_compat()?;
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("captain")
    );
    assert_eq!(snapshot.messages().unread("captain")?[0].receipt, 1);
    Ok(())
}

#[test]
fn a_version_eleven_room_reads_watch_handover_count_without_migrating()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO watch_set
            (recipient, name, command, cwd, every, state, added_by, added_at, revision)
         VALUES ('captain', 'ci', 'true', '/', 120, 'on', 'captain', 100, 1);
         INSERT INTO watch_handover (seat, probe, fingerprint, handed_at)
         VALUES ('captain', 'ci', 'fp-1', 100);",
    )?;

    rewind_room(root.path(), |connection| {
        drop_roster_details(connection)?;
        connection.execute_batch(
            "DROP TABLE room_request;
             DROP TABLE hook_waiter;
             ALTER TABLE watch_handover DROP COLUMN absent_reads;
             PRAGMA user_version = 11;",
        )
    })?;

    let snapshot = store.read_compat()?;
    assert_eq!(snapshot.watch().list()?[0].remembered, 1);
    drop(snapshot);
    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    assert_eq!(
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        11
    );
    Ok(())
}

#[test]
fn a_version_twelve_room_reads_seat_binding_and_unread_mail_without_migrating()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let session = SessionId::try_new("claude-receiver")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen, hook_provider, hook_busy)
         VALUES ('captain', 'claude-receiver', 0, 'claude', 0), ('chief', NULL, 0, NULL, NULL);
         INSERT INTO messages (receipt, sender, recipient, id, body, sent)
         VALUES (1, 'chief', 'captain', 'first', 'retained', 100);",
    )?;

    rewind_room(root.path(), |connection| {
        drop_roster_details(connection)?;
        connection.execute_batch(
            "DROP TABLE room_request;
             DROP TABLE hook_waiter;
             PRAGMA user_version = 12;",
        )
    })?;

    let snapshot = store.read_compat()?;
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("captain")
    );
    assert_eq!(snapshot.messages().unread("captain")?[0].receipt, 1);
    drop(snapshot);
    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    assert_eq!(
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        12
    );
    Ok(())
}

#[test]
fn a_version_thirteen_room_reads_empty_roster_and_existing_records()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let session = SessionId::try_new("session")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen) VALUES ('chief', 'session', 0);
         INSERT INTO messages (sender, recipient, id, body, sent)
         VALUES ('chief', 'chief', 'id', 'body', 100);",
    )?;
    rewind_room(root.path(), |db| {
        drop_roster_details(db)?;
        db.execute_batch(
            "INSERT INTO watch_set (recipient,name,command,cwd,every,state,added_by,added_at)
             VALUES ('chief','probe','true','/',10,'on','chief',100);
             DROP TABLE room_request;
             DROP TABLE roster_seat; PRAGMA user_version = 13;",
        )
    })?;

    let snapshot = store.read_compat()?;
    assert!(snapshot.roster().seats()?.is_empty());
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("chief")
    );
    assert_eq!(snapshot.messages().unread("chief")?[0].body, "body");
    assert_eq!(snapshot.watch().list()?.len(), 1);
    Ok(())
}

#[test]
fn a_version_fourteen_room_reads_empty_grants_and_existing_records()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let session = SessionId::try_new("grant-session")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen) VALUES ('chief', 'grant-session', 0);
         INSERT INTO roster_seat (name, role) VALUES ('chief', 'chief');
         INSERT INTO messages (sender, recipient, id, body, sent)
         VALUES ('chief', 'chief', 'id', 'body', 100);",
    )?;
    rewind_room(root.path(), |db| {
        drop_roster_details(db)?;
        db.execute_batch(
            "DROP TABLE room_request;
             DROP TABLE room_grant; PRAGMA user_version = 14;",
        )
    })?;

    let snapshot = store.read_compat()?;
    assert!(snapshot.grants().active()?.is_empty());
    assert!(snapshot.grants().history()?.is_empty());
    assert_eq!(snapshot.roster().seats()?.len(), 1);
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("chief")
    );
    assert_eq!(snapshot.messages().unread("chief")?[0].body, "body");
    Ok(())
}

#[test]
fn a_version_fifteen_room_reads_empty_requests_and_existing_records_without_migrating()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen) VALUES ('chief', NULL, 0);
         INSERT INTO roster_seat (name, role) VALUES ('chief', 'chief');
         INSERT INTO messages (sender, recipient, id, body, sent)
         VALUES ('chief', 'chief', 'id', 'body', 100);",
    )?;

    rewind_room(root.path(), |db| {
        drop_roster_details(db)?;
        db.execute_batch("DROP TABLE room_request; PRAGMA user_version = 15;")
    })?;

    let snapshot = store.read_compat()?;
    assert!(snapshot.requests().list()?.is_empty());
    assert!(snapshot.requests().get("req-trial-new")?.is_none());
    assert_eq!(snapshot.roster().seats()?.len(), 1);
    assert_eq!(snapshot.messages().unread("chief")?[0].body, "body");
    drop(snapshot);
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        15
    );
    Ok(())
}

#[test]
fn a_version_sixteen_room_reads_request_with_empty_overturned_and_default_binds()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        r#"INSERT INTO room_request (
                id, asker, class, workspace, record, ask, options, recommendation,
                blocking, opened_at, updated_at, holder, settlement, advice
            ) VALUES (
                'req-v16', 'chief', 'design', 'all', 'rec', 'Proceed?',
                '[{"label":"a","text":"Yes"},{"label":"b","text":"No"}]',
                'a', 0, 120000000001, 120000000001, NULL, NULL, '[]'
            );"#,
    )?;
    rewind_room(root.path(), |db| {
        drop_roster_details(db)?;
        db.execute_batch(
            "ALTER TABLE room_request DROP COLUMN overturned; PRAGMA user_version = 16;",
        )
    })?;

    let requests = store.read_compat()?.requests().list()?;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].id, "req-v16");
    assert!(requests[0].overturned.is_empty());
    assert_eq!(requests[0].binds, ["all"]);
    Ok(())
}

#[test]
fn a_version_eighteen_room_reads_as_active_without_migrating()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen) VALUES ('chief', NULL, 0);
         INSERT INTO roster_application (applied_at, applied_by) VALUES (200, 'chief');",
    )?;
    let path = root.path().join("inbox.sqlite3");
    rewind_room(root.path(), |db| {
        drop_admiral(db)?;
        db.execute_batch("DROP TABLE room_close; PRAGMA user_version = 18;")
    })?;
    let before = std::fs::read(&path)?;
    {
        let snapshot = store.read_compat()?;
        assert_eq!(snapshot.closure()?, None);
        assert_eq!(
            snapshot.roster().application()?,
            Some((200, Some("chief".to_owned())))
        );
    }
    assert!(!store.is_closed()?);
    assert_eq!(before, std::fs::read(&path)?);
    Ok(())
}

#[test]
fn a_release_nineteen_room_keeps_existing_admiral_binding_and_plain_mail_on_read()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let session = SessionId::try_new("taken-admiral")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen) VALUES ('chief', NULL, 0);
         INSERT INTO messages (sender, recipient, id, body, sent)
         VALUES ('chief', 'chief', 'note', 'kept', 100);",
    )?;
    rewind_room(root.path(), |db| {
        drop_admiral(db)?;
        // An earlier build let a session join under the name.
        db.execute_batch(
            "INSERT INTO seats (name, session_id, seen) VALUES ('admiral', 'taken-admiral', 150);
             PRAGMA user_version = 19;",
        )
    })?;
    let snapshot = store.read_compat()?;
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("admiral")
    );
    let kept = snapshot.messages().unread("chief")?;
    assert_eq!((kept[0].body.as_str(), kept[0].terminal), ("kept", false));
    Ok(())
}

#[test]
fn a_release_twenty_one_room_keeps_its_grants_as_the_rooms_own()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::GrantOrigin;

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO room_grant (
            effect, target_kind, target, class, workspace, limit_text, lifetime,
            source, entered_by, entered_at, entered_at_ns, origin
         ) VALUES (
            'grant', 'rank', 'chief', 'direction', 'all', NULL, 'day',
            'advisor chat 12:00', NULL, 200, 0, 'room'
         ), (
            'withhold', 'rank', 'chief', 'direction', 'all', NULL, 'day',
            'older record', NULL, 100, 0, 'room'
         );
         UPDATE room_grant SET revoked_at = 150 WHERE entered_at = 100;",
    )?;
    rewind_room(root.path(), |db| {
        drop_house(db)?;
        db.execute_batch("PRAGMA user_version = 21;")
    })?;

    let snapshot = store.read_compat()?;
    let grants = snapshot.grants().active()?;
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].origin, GrantOrigin::Room);
    let history = snapshot.grants().history()?;
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].revoked_at, Some(150));
    assert_eq!(history[1].revoked_by, None);
    assert!(snapshot.grants().house_classes()?.is_empty());
    Ok(())
}

#[test]
fn a_new_room_has_the_admiral_seat_from_the_start() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(root.path(), "")?;
    let snapshot = store.read_compat()?;
    assert_eq!(snapshot.seats().names()?, ["admiral"]);
    assert_eq!(
        snapshot.seats().by_session(&SessionId::try_new("any")?)?,
        None
    );
    Ok(())
}

#[test]
fn a_release_twenty_two_room_reads_plain_mail_without_request_links()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen) VALUES ('chief', NULL, 0);
         INSERT INTO messages (sender, recipient, id, body, sent)
         VALUES ('chief', 'admiral', 'plain-1', 'Keep this mail', 100);",
    )?;
    rewind_room(root.path(), |db| {
        drop_request_mail(db)?;
        db.execute_batch("PRAGMA user_version = 22;")
    })?;

    let snapshot = store.read_compat()?;
    let unread = snapshot.messages().unread("admiral")?;
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].id, "plain-1");
    assert_eq!(unread[0].request_id, None);
    assert_eq!(unread[0].reply_to, None);
    assert!(snapshot.messages().thread_links()?.is_empty());
    Ok(())
}

#[test]
fn a_version_twenty_four_room_reads_codex_seat_binding_without_migrating()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let session = SessionId::try_new("receiver")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO seats (name, session_id, seen, hook_provider, hook_busy)
         VALUES ('captain', 'receiver', 0, 'codex', 0), ('chief', NULL, 0, NULL, NULL);",
    )?;

    rewind_room(root.path(), |connection| {
        drop_rules(connection)?;
        connection.execute_batch(
            "CREATE TABLE seats_prior(
                name TEXT PRIMARY KEY,
                session_id TEXT UNIQUE,
                seen INTEGER NOT NULL,
                hook_provider TEXT CHECK(hook_provider IN ('claude', 'codex')),
                hook_busy INTEGER CHECK(hook_busy IN (0, 1)),
                wake_requested INTEGER NOT NULL DEFAULT 0 CHECK(wake_requested IN (0, 1))
            ) STRICT;
            INSERT INTO seats_prior(
                name, session_id, seen, hook_provider, hook_busy, wake_requested)
            SELECT name, session_id, seen, hook_provider, hook_busy, wake_requested FROM seats;
            DROP TABLE seats;
            ALTER TABLE seats_prior RENAME TO seats;
            PRAGMA user_version = 24;",
        )
    })?;

    let snapshot = store.read_compat()?;
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("captain")
    );
    drop(snapshot);
    let still_old = Connection::open(root.path().join("inbox.sqlite3"))?;
    assert_eq!(
        still_old.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        24
    );
    Ok(())
}

#[test]
fn a_release_twenty_five_room_reads_empty_rules_and_keeps_grants()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO room_grant (
            effect, target_kind, target, class, workspace, limit_text, lifetime,
            source, entered_by, entered_at, entered_at_ns, origin
         ) VALUES (
            'grant', 'rank', 'chief', 'direction', 'all', NULL, 'day',
            'advisor chat 12:00', NULL, 200, 0, 'room'
         );",
    )?;
    rewind_room(root.path(), |db| {
        drop_rules(db)?;
        db.execute_batch("PRAGMA user_version = 25;")
    })?;

    let snapshot = store.read_compat()?;
    assert_eq!(snapshot.grants().active()?.len(), 1);
    assert!(snapshot.rules().subjects()?.is_empty());
    assert!(snapshot.rules().active()?.is_empty());
    assert!(snapshot.rules().retired()?.is_empty());
    assert!(snapshot.rules().get("any")?.is_none());
    Ok(())
}

#[test]
fn a_release_twenty_six_room_reads_without_migrating_card_tables()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO roster_seat (name, role, model) VALUES ('chief', 'chief', 'opus');
         INSERT INTO roster_application (applied_at, applied_by, version)
         VALUES (500, 'chief', 2);",
    )?;

    let path = root.path().join("inbox.sqlite3");
    rewind_room(root.path(), |db| {
        drop_cards(db)?;
        db.execute_batch("PRAGMA user_version = 26;")
    })?;
    let before = std::fs::read(&path)?;
    let snapshot = store.read_compat()?;
    assert!(snapshot.cards().get("chief")?.is_none());
    let seats = snapshot.roster().seats()?;
    assert_eq!(seats[0].model.as_deref(), Some("opus"));
    assert_eq!(snapshot.roster().card_context(&seats[0])?.version, None);
    assert!(snapshot.roster().workspaces()?.is_empty());
    assert_eq!(
        snapshot.roster().application()?,
        Some((500, Some("chief".to_owned())))
    );
    drop(snapshot);
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn a_release_twenty_seven_request_reads_as_binding_its_own_workspace()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        r#"INSERT INTO room_request (
                id, asker, class, workspace, record, ask, options, recommendation,
                blocking, opened_at, updated_at, holder, settlement, advice, overturned, binds
            ) VALUES (
                'req-trial-old', 'app-capt', 'design', 'app', 'task-1', 'Ship it?',
                '[{"label":"a","text":"Yes"},{"label":"b","text":"No"}]',
                'a', 0, 120000000001, 120000000001, 'chief', NULL, '[]', '[]', '["app"]'
            );"#,
    )?;

    let path = root.path().join("inbox.sqlite3");
    rewind_room(root.path(), |db| {
        drop_request_binds(db)?;
        db.execute_batch("PRAGMA user_version = 27;")
    })?;

    // Read-only access at version 27 does not migrate and defaults binds to [workspace].
    let before = std::fs::read(&path)?;
    let snapshot = store.read_compat()?;
    let read_get = snapshot
        .requests()
        .get("req-trial-old")?
        .ok_or("missing legacy request")?;
    assert_eq!(read_get.binds, ["app"]);
    let read_list = snapshot.requests().list()?;
    assert_eq!(read_list.len(), 1);
    assert_eq!(read_list[0].binds, ["app"]);
    drop(snapshot);
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn a_settlement_stored_before_workspace_authority_still_decodes_and_encodes_the_same()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{RequestSettlement, WorkspaceAuthority};

    let stored = concat!(
        r#"{"option":"a","seat":"chief","grant_id":3,"limit":"reversible","#,
        r#""note":null,"at":"1970-01-01T00:02:00Z"}"#
    );
    let old: RequestSettlement = serde_json::from_str(stored)?;
    assert_eq!(old.grant_id, Some(3));
    assert_eq!(old.limit.as_deref(), Some("reversible"));
    assert!(old.workspaces.is_empty());
    assert!(old.reopened_by.is_none());
    assert!(!old.reopened_terminal);
    assert!(old.reopened_at.is_none());
    let encoded_old = serde_json::to_string(&old)?;
    assert!(
        !encoded_old.contains("workspaces"),
        "a single-workspace settlement keeps its stored shape"
    );
    assert!(
        !encoded_old.contains("reopened_"),
        "a settlement stored before reopen tracking keeps its stored shape"
    );

    let multi = RequestSettlement {
        workspaces: vec![
            WorkspaceAuthority {
                workspace: "app".to_owned(),
                grant_id: Some(3),
                limit: Some("reversible".to_owned()),
            },
            WorkspaceAuthority {
                workspace: "web".to_owned(),
                grant_id: None,
                limit: None,
            },
        ],
        ..old
    };
    let again: RequestSettlement = serde_json::from_str(&serde_json::to_string(&multi)?)?;
    assert_eq!(again.workspaces, multi.workspaces);
    Ok(())
}

#[test]
fn an_audit_event_names_a_request_and_rows_without_one_still_read() -> Result<(), serde_json::Error>
{
    let earlier = r#"{
        "at": "2026-12-01T12:00:00Z",
        "command": "request open",
        "inputs": {"record": "redacted", "blocking": {"flag": true}, "settle": "absent"},
        "status": "success",
        "target": "req-room-1",
        "duration_ms": 3
    }"#;
    let event: AuditEvent = serde_json::from_str(earlier)?;
    assert_eq!(event.inputs.map(|inputs| inputs.len()), Some(3));

    let named = r#"{
        "at": "2026-12-10T12:00:00Z",
        "actor": null,
        "command": "request open",
        "inputs": {"after": {"request": "req-room-1"}},
        "status": "success",
        "target": "req-room-2",
        "error_code": null,
        "duration_ms": 3
    }"#;
    let event: AuditEvent = serde_json::from_str(named)?;
    let inputs = event.inputs.clone().unwrap_or_default();
    assert_eq!(
        inputs.get("after"),
        Some(&AuditInput::Request("req-room-1".into()))
    );
    assert_eq!(
        serde_json::to_value(&event)?,
        serde_json::from_str::<serde_json::Value>(named)?
    );
    Ok(())
}

#[test]
fn a_release_twenty_eight_room_reads_seat_workspace_without_migrating()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(
        root.path(),
        "INSERT INTO roster_seat (name, role, workspace)
         VALUES ('chief', 'chief', NULL), ('orbit-capt', 'captain', 'orbit');
         INSERT INTO roster_application (applied_at, applied_by, version)
         VALUES (500, 'chief', 3);",
    )?;

    let path = root.path().join("inbox.sqlite3");
    rewind_room(root.path(), |db| {
        drop_procedures(db)?;
        db.execute_batch("PRAGMA user_version = 28;")
    })?;

    // Read-only access at version 28 does not migrate and preserves the single-workspace
    // roster view.
    let before = std::fs::read(&path)?;
    let snapshot = store.read_compat()?;
    let seats = snapshot.roster().seats()?;
    assert_eq!(seats.len(), 2);
    assert_eq!(seats[1].name, "orbit-capt");
    assert_eq!(seats[1].workspaces, ["orbit"]);
    drop(snapshot);
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

fn divided_room_sql(close_at: Option<i64>) -> String {
    let mut sql = String::from(
        r#"
        INSERT INTO seats (name, session_id, seen) VALUES
            ('0-chief-core', 'sess-core', 410),
            ('0-chief-web', NULL, 420),
            ('orbit-capt', NULL, 430),
            ('site-capt', NULL, 440);
        INSERT INTO roster_seat (name, role, workspace, reports_to, crew) VALUES
            ('0-chief-core', 'chief', 'hq', NULL, 'opus'),
            ('0-chief-web', 'chief', 'hq', NULL, NULL),
            ('0-aide', 'aide', NULL, '0-chief-core', NULL),
            ('arch-adv', 'advisor', NULL, '0-chief-core', NULL),
            ('orbit-capt', 'captain', 'orbit', '0-chief-core', 'codex'),
            ('orbit-sgt', 'sergeant', 'orbit', 'orbit-capt', NULL),
            ('scribe-capt', 'captain', 'scribe', '0-chief-core', NULL),
            ('site-capt', 'captain', 'site', '0-chief-web', NULL);
        INSERT INTO roster_seat_workspace (seat, position, workspace) VALUES
            ('0-chief-core', 0, 'hq'),
            ('0-chief-web', 0, 'hq'),
            ('orbit-capt', 0, 'orbit'),
            ('orbit-sgt', 0, 'orbit'),
            ('scribe-capt', 0, 'scribe'),
            ('site-capt', 0, 'site');
        INSERT INTO roster_route (from_seat, to_seat) VALUES
            ('orbit-capt', '0-chief-core'),
            ('site-capt', '0-chief-web');
        INSERT INTO roster_workspace (name, selector, repo, base) VALUES
            ('orbit', 'ws:orbit', 'example/orbit', 'agent-main');
        INSERT INTO roster_application (applied_at, applied_by, version, skill, house_rules)
        VALUES (400, '0-chief-core', 3, '/skill', '/house');
        INSERT INTO seat_card (seat, filed_at, filed_by)
        VALUES ('orbit-capt', 405, '0-chief-core');
        INSERT INTO seat_card_line (seat, position, label, text)
        VALUES ('orbit-capt', 1, 'handoff', 'watch orbit queue');
        INSERT INTO room_grant (
            effect, target_kind, target, class, workspace, limit_text, lifetime,
            source, entered_by, entered_at, entered_at_ns, origin
        ) VALUES
            ('grant', 'rank', 'chief', 'direction', 'orbit', 'reversible', 'day',
             'opening chat', 'admiral', 410, 0, 'room'),
            ('withhold', 'seat', 'site-capt', 'merge', 'site', NULL, 'day',
             'opening chat', 'admiral', 411, 0, 'room');
        INSERT INTO room_house_catalog (name, covers, holder, note)
        VALUES ('custom', 'Custom scope', 'admiral', 'note');
        INSERT INTO room_house_subject (name, covers)
        VALUES ('drain', 'Starting and winding down drains');
        INSERT INTO room_rule (
            id, rule, targets, workspaces, about, source, supersedes, instead_of, beside,
            enforced_by, lifetime, origin, entered_by, entered_at, entered_at_ns,
            retired_at, retired_by
        ) VALUES
            ('admiral-starts-drains', 'The admiral starts drains.', '["captain"]', '["all"]',
             '["drain"]', 'chat 2026-12-07', '[]', '[]', '[]', NULL, 'standing', 'house',
             '0-chief-core', 300, 0, NULL, NULL),
            ('old-rule', 'Retired guidance.', '["captain"]', '["all"]',
             '["drain"]', 'chat 2026-12-01', '[]', '[]', '[]', NULL, 'standing', 'house',
             '0-chief-core', 200, 0, 250, '0-chief-core');
        INSERT INTO room_request (
            id, asker, class, workspace, record, ask, options, recommendation,
            blocking, opened_at, updated_at, holder, settlement, advice, overturned, binds
        ) VALUES
            ('req-div-open', 'orbit-capt', 'direction', 'orbit', 'task-101',
             'Approve cross-repo schema prep?',
             '[{"label":"a","text":"Proceed"},{"label":"b","text":"Hold"}]',
             'a', 1, 500000000001, 500000000001, '0-chief-core', NULL,
             '[{"seat":"arch-adv","option":"a","note":"Keep append-only migrations.",'
             || '"at":"1970-01-01T00:08:20.000000001Z"}]',
             '[]', '["orbit","scribe"]'),
            ('req-div-settled', 'site-capt', 'staffing', 'site', 'task-102',
             'Pause site drain?',
             '[{"label":"a","text":"Pause"},{"label":"b","text":"Continue"}]',
             'a', 0, 500000000001, 600000000001, NULL,
             '{"option":"a","seat":"0-chief-web","grant_id":1,"limit":"reversible",'
             || '"note":"paused cleanly","at":"1970-01-01T00:10:00.000000001Z"}',
             '[]', '[]', '["site"]');
        INSERT INTO messages (
            receipt, sender, recipient, id, body, ack, sent, request_id, reply_to
        ) VALUES
            (1, 'orbit-capt', '0-chief-core', 'm-1', 'Core division ready.', 1, 510,
             'req-div-open', NULL),
            (2, '0-chief-core', 'orbit-capt', 'm-2', 'Acknowledged.', 0, 520, NULL, 1);
        INSERT INTO audit (event)
        VALUES (
            '{"at":"2026-12-01T10:00:00Z","command":"mail join",'
            || '"status":"success","duration_ms":1}'
        );
        "#,
    );
    if let Some(at) = close_at {
        sql.push_str(&format!(
            "INSERT INTO room_close (singleton, closed_at, closed_by)
             VALUES (1, {at}, '0-chief-core');"
        ));
    }
    sql
}

#[test]
fn a_pre_change_divided_room_fixture_preserves_labels_grants_decisions_mail_and_close_state()
-> Result<(), Box<dyn std::error::Error>> {
    use cw_base::Kind;
    use formation_store::contract::{GrantEffect, RequestState};

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = seed_room(root.path(), &divided_room_sql(Some(900)))?;

    // Rewind the fixture to the exact pre-change release 32 schema (no group tables).
    let path = root.path().join("inbox.sqlite3");
    rewind_room(root.path(), |db| {
        drop_groups(db)?;
        db.execute_batch("PRAGMA user_version = 32;")
    })?;

    let before = std::fs::read(&path)?;
    assert!(store.is_closed()?);

    let snapshot = store.read_compat()?;
    let seats = snapshot.roster().seats()?;
    let labels: Vec<(&str, &str)> = seats
        .iter()
        .map(|seat| (seat.name.as_str(), seat.role.as_str()))
        .collect();
    assert_eq!(
        labels,
        [
            ("0-aide", "aide"),
            ("0-chief-core", "chief"),
            ("0-chief-web", "chief"),
            ("arch-adv", "advisor"),
            ("orbit-capt", "captain"),
            ("orbit-sgt", "sergeant"),
            ("scribe-capt", "captain"),
            ("site-capt", "captain"),
        ]
    );
    let workspaces = snapshot.roster().workspaces()?;
    assert_eq!(workspaces.len(), 1);
    assert_eq!(workspaces["orbit"].repo.as_deref(), Some("example/orbit"));
    let orbit_capt = seats
        .iter()
        .find(|seat| seat.name == "orbit-capt")
        .ok_or("missing orbit-capt")?;
    let card_ctx = snapshot.roster().card_context(orbit_capt)?;
    assert_eq!(card_ctx.version, Some(3));
    assert_eq!(card_ctx.crew.as_deref(), Some("codex"));
    assert_eq!(card_ctx.recipients, ["0-chief-core"]);
    let card = snapshot
        .cards()
        .get("orbit-capt")?
        .ok_or("missing orbit-capt card")?;
    assert_eq!(card.filed_by, "0-chief-core");
    assert_eq!(card.lines.len(), 1);
    assert_eq!(card.lines[0].label, "handoff");

    let grants = snapshot.grants().active()?;
    assert_eq!(grants.len(), 2);
    assert_eq!(grants[0].effect, GrantEffect::Grant);
    assert_eq!(grants[0].target, "chief");
    assert_eq!(grants[1].effect, GrantEffect::Withhold);
    assert_eq!(grants[1].target, "site-capt");
    assert_eq!(snapshot.grants().house_classes()?[0].name, "custom");

    assert_eq!(snapshot.rules().subjects()?[0].name, "drain");
    assert_eq!(snapshot.rules().active()?[0].id, "admiral-starts-drains");
    assert_eq!(snapshot.rules().retired()?[0].id, "old-rule");
    assert_eq!(
        snapshot
            .rules()
            .get("admiral-starts-drains")?
            .map(|rule| rule.id),
        Some("admiral-starts-drains".to_owned())
    );

    let requests = snapshot.requests().list()?;
    assert_eq!(requests.len(), 2);
    let open = snapshot
        .requests()
        .get("req-div-open")?
        .ok_or("missing open request")?;
    assert_eq!(open.binds, ["orbit", "scribe"]);
    assert_eq!(open.advice.len(), 1);
    assert!(matches!(
        open.state,
        RequestState::Open {
            holder: Some(ref holder)
        } if holder == "0-chief-core"
    ));
    let settled = snapshot
        .requests()
        .get("req-div-settled")?
        .ok_or("missing settled request")?;
    assert!(matches!(
        settled.state,
        RequestState::Settled(ref settlement) if settlement.seat == "0-chief-web"
    ));

    assert!(snapshot.seats().contains("orbit-capt")?);
    assert!(!snapshot.seats().contains("nobody")?);
    assert!(
        snapshot
            .seats()
            .presence()?
            .contains(&("orbit-capt".to_owned(), 430))
    );
    let mailboxes = snapshot.seats().mailboxes()?;
    let capt_box = mailboxes
        .iter()
        .find(|box_| box_.name == "orbit-capt")
        .ok_or("missing orbit-capt mailbox")?;
    assert_eq!((capt_box.undelivered, capt_box.unacknowledged), (1, 1));

    let unread = snapshot.messages().unread("orbit-capt")?;
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].body, "Acknowledged.");
    let (sent_total, sent_rows) = snapshot.messages().sent("orbit-capt", 10)?;
    assert_eq!(sent_total, 1);
    assert!(matches!(sent_rows[0].state, DeliveryState::Acked));
    let log = snapshot.messages().log(&LogQuery {
        caller: None,
        seat: Some("orbit-capt"),
        with: None,
        since: None,
        no_watch: false,
        limit: 10,
        receipts: None,
    })?;
    assert_eq!(log.len(), 2);
    let filtered = snapshot.messages().log_matching(
        &LogQuery {
            caller: None,
            seat: None,
            with: None,
            since: None,
            no_watch: false,
            limit: 10,
            receipts: None,
        },
        |receipt| receipt == 2,
    )?;
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].receipt, 2);
    let links = snapshot.messages().thread_links()?;
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].request_id.as_deref(), Some("req-div-open"));
    assert_eq!(links[1].reply_to, Some(1));

    assert_eq!(
        snapshot.first_join()?.as_deref(),
        Some("2026-12-01T10:00:00Z")
    );
    assert_eq!(snapshot.closure()?, Some((900, "0-chief-core".to_owned())));
    drop(snapshot);

    // Read-only access never migrates the pre-change divided room.
    assert_eq!(std::fs::read(&path)?, before);
    let verify = Connection::open(&path)?;
    assert_eq!(
        verify.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        32
    );

    // A room carrying an interim group_record is refused by `read_compat`.
    let interim_root = cw_testkit::TempRoot::new("FORMATION")?;
    let interim = seed_room(
        interim_root.path(),
        "INSERT INTO group_record (
            singleton, group_id, id_origin, format_version, revision,
            opening_attempt, lifecycle, opened_at, updated_at
         ) VALUES (1, 'g-old', 'local', 2, 1, 'one', 'active', 1, 1);",
    )?;
    let err = interim
        .read_compat()
        .err()
        .ok_or("interim group room must be refused")?;
    assert_eq!(err.kind(), Kind::Incompatible);
    assert_eq!(err.code(), "interim_group");
    Ok(())
}

#[test]
fn an_active_legacy_divided_room_takes_an_old_writer_and_remains_readable()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let rooms = root.path().join("rooms");
    let room_root = rooms.join("legacy-div");
    let store = seed_room(&room_root, &divided_room_sql(None))?;

    let path = room_root.join("inbox.sqlite3");
    rewind_room(&room_root, |db| {
        drop_groups(db)?;
        db.execute_batch("PRAGMA user_version = 32;")
    })?;

    // Pre-change binary (32 migrations) can still write after this build reads the room.
    let _ = store.read_compat()?;
    cw_sqlite::Db::new(&path, PRE_CHANGE_SCHEMA_STEPS).write(|tx| {
        tx.execute(
            "INSERT INTO messages(sender, recipient, id, body, ack, sent)
             VALUES ('0-chief-web', 'site-capt', 'm-old-writer', 'Finish site.', 0, 960)",
            [],
        )
        .map_err(|err| cw_sqlite::Error::sqlite("insert legacy mail", &path, err))?;
        Ok::<(), cw_sqlite::Error>(())
    })?;

    let snap = store.read_compat()?;
    assert_eq!(snap.closure()?, None);
    assert_eq!(snap.messages().unread("site-capt")?.len(), 1);
    assert_eq!(snap.messages().unread("site-capt")?[0].id, "m-old-writer");
    Ok(())
}
