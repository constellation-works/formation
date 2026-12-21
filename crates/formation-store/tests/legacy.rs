//! Exercise the shipped unversioned SQLite format at the public store boundary.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up and reads back fixture files; production code uses cw_fs"
)]

use cw_sqlite::rusqlite::Connection;
use formation_store::contract::{
    AuditEvent, AuditInput, AuditStatus, HookProvider, NewWatch, WatchHandover,
};
use formation_store::{SessionId, Store};
use std::os::unix::fs::PermissionsExt;

/// 32 dummy steps modeling a pre-change binary (schema version 32 before versioned groups).
const PRE_CHANGE_SCHEMA_STEPS: &[cw_sqlite::Step] = &[cw_sqlite::Step::sql("SELECT 1;"); 32];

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
fn upgrade_retains_seats_and_pending_receipts() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let path = root.path().join("inbox.sqlite3");
    let old = cw_sqlite::rusqlite::Connection::open(&path)?;
    old.execute_batch(
        "CREATE TABLE seats(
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
    assert!(store.write(|tx| tx.seats().touch("captain", 102))?);
    assert_eq!(
        store.read()?.seats().names()?,
        ["admiral", "captain", "chief"]
    );

    let pending = store.read()?.messages().unread("captain")?;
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
    assert!(store.read()?.seats().idle_codex("captain")?.is_none());
    Ok(())
}

#[test]
fn new_room_tables_have_singular_names() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|_| Ok(()))?;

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
        16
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

    // Room schema migrations remain at version 33 untouched.
    let room_root = root.path().join("room");
    let room = Store::create(&room_root)?;
    room.write(|_| Ok(()))?;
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
    assert!(snap.transfers().list()?.is_empty());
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
            .holds_lease("captain", 1, &session, 100)?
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
            schema_version: 16,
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
fn upgrade_to_the_watch_set_retains_mail_and_handovers() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|tx| {
        tx.seats().bind("captain", None)?;
        tx.seats().bind("chief", None)?;
        tx.messages()
            .insert("chief", "captain", "first", "retained", 100)?;
        tx.watch().mark_handed("captain", "ci", "fp-1", 100)?;
        Ok(())
    })?;

    // Rewind the room to the schema before the watch set, as an earlier build left it.
    let path = root.path().join("inbox.sqlite3");
    let connection = cw_sqlite::rusqlite::Connection::open(&path)?;
    drop_roster_details(&connection)?;
    drop_hook_state(&connection)?;
    connection.execute_batch(
        "DROP TABLE watch_reader; DROP TABLE watch_participant;
         DROP TABLE watch_set; PRAGMA user_version = 7;",
    )?;
    drop(connection);

    assert!(store.read()?.watch().list()?.is_empty());
    store.write(|tx| {
        let watch = NewWatch {
            recipient: "captain",
            name: "ci",
            command: "true",
            cwd: "/",
            every: 120,
            added_by: "chief",
            added_at: 200,
        };
        assert!(!tx.watch().put(&watch)?);
        Ok(())
    })?;

    let snapshot = store.read()?;
    let watches = snapshot.watch().list()?;
    assert_eq!(watches.len(), 1);
    assert_eq!((watches[0].name.as_str(), watches[0].remembered), ("ci", 1));
    let pending = snapshot.messages().unread("captain")?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].body, "retained");
    Ok(())
}

#[test]
fn upgrade_to_the_reader_retains_existing_watch_rows() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let watch = NewWatch {
        recipient: "captain",
        name: "ci",
        command: "true",
        cwd: "/",
        every: 120,
        added_by: "captain",
        added_at: 100,
    };
    store.write(|tx| tx.watch().put(&watch))?;

    let connection = cw_sqlite::rusqlite::Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&connection)?;
    drop_hook_state(&connection)?;
    connection.execute_batch(
        "DROP TABLE watch_reader; DROP TABLE watch_participant;
         ALTER TABLE watch_set DROP COLUMN revision; PRAGMA user_version = 8;",
    )?;
    let snapshot = store.read()?;
    assert_eq!(snapshot.watch().list()?[0].command, "true");
    assert!(snapshot.watch().readers(100)?.reader.is_none());
    assert_eq!(
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        8
    );
    drop(snapshot);
    drop(connection);

    store.write(|tx| {
        tx.watch_reader().register("captain", 1, 100, 145)?;
        let entry = tx.watch().list()?.remove(0);
        assert!(tx.watch().record_read(&entry, 101, "ok, 0 items")?);
        Ok(())
    })?;
    let snapshot = store.read()?;
    assert_eq!(snapshot.watch().list()?[0].last_read, Some(101));
    assert!(snapshot.watch().readers(101)?.reader.is_some());
    Ok(())
}

#[test]
fn upgrade_keeps_binding_without_granting_a_wake() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let session = SessionId::try_new("receiver")?;
    let receipt = store.write(|tx| {
        tx.seats().bind("captain", Some(&session))?;
        tx.seats().bind("chief", None)?;
        tx.messages()
            .insert("chief", "captain", "first", "retained", 100)
    })?;
    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&connection)?;
    drop_hook_state(&connection)?;
    connection.execute_batch("PRAGMA user_version = 9;")?;
    drop(connection);

    let snapshot = store.read()?;
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("captain")
    );
    assert!(snapshot.seats().idle_codex("captain")?.is_none());
    drop(snapshot);

    assert!(store.write(|tx| tx.seats().touch("captain", 102))?);
    let snapshot = store.read()?;
    assert!(snapshot.seats().idle_codex("captain")?.is_none());
    assert_eq!(snapshot.messages().unread("captain")?[0].receipt, receipt);
    drop(snapshot);

    assert!(store.write(|tx| tx.seats().mark_hook(&session, HookProvider::Codex, false))?);
    assert_eq!(store.read()?.seats().idle_codex("captain")?, Some(session));
    Ok(())
}

#[test]
fn upgrade_to_watch_absence_retains_handovers_with_zero_missed_reads()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|tx| {
        tx.watch().put(&NewWatch {
            recipient: "captain",
            name: "ci",
            command: "true",
            cwd: "/",
            every: 120,
            added_by: "captain",
            added_at: 100,
        })?;
        tx.watch().mark_handed("captain", "ci", "fp-1", 100)?;
        Ok(())
    })?;

    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&connection)?;
    connection.execute_batch(
        "DROP TABLE room_request;
         DROP TABLE hook_waiter;
         ALTER TABLE watch_handover DROP COLUMN absent_reads;
         PRAGMA user_version = 11;",
    )?;
    let snapshot = store.read()?;
    assert_eq!(snapshot.watch().list()?[0].remembered, 1);
    assert_eq!(
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        11
    );
    drop(snapshot);
    drop(connection);

    let remembered = store.write(|tx| tx.watch().remembered("captain", "ci"))?;
    assert_eq!(
        remembered,
        vec![WatchHandover {
            fingerprint: "fp-1".to_owned(),
            absent_reads: 0,
        }]
    );
    Ok(())
}

#[test]
fn upgrade_to_hook_waiter_retains_mail_and_seat_links() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let session = SessionId::try_new("claude-receiver")?;
    let receipt = store.write(|tx| {
        tx.seats().bind("captain", Some(&session))?;
        tx.seats().bind("chief", None)?;
        tx.seats()
            .mark_hook(&session, HookProvider::Claude, false)?;
        tx.messages()
            .insert("chief", "captain", "first", "retained", 100)
    })?;

    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&connection)?;
    connection.execute_batch(
        "DROP TABLE room_request;
         DROP TABLE hook_waiter;
         PRAGMA user_version = 12;",
    )?;
    let snapshot = store.read()?;
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("captain")
    );
    assert!(
        !snapshot
            .hook_waiter()
            .holds_lease("captain", 1, &session, 100)?
    );
    assert_eq!(snapshot.messages().unread("captain")?[0].receipt, receipt);
    assert_eq!(
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        12
    );
    drop(snapshot);
    drop(connection);

    let token = store.write(|tx| tx.hook_waiter().claim("captain", &session, 42, 101, 146))?;
    assert_eq!(token, Some(1));
    let snapshot = store.read()?;
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("captain")
    );
    assert!(
        snapshot
            .hook_waiter()
            .holds_lease("captain", 1, &session, 145)?
    );
    let unread = snapshot.messages().unread("captain")?;
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].receipt, receipt);
    assert_eq!(unread[0].body, "retained");
    Ok(())
}

#[test]
fn upgrade_to_roster_preserves_room_records() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let session = SessionId::try_new("session")?;
    store.write(|tx| {
        tx.seats().bind("chief", Some(&session))?;
        tx.messages().insert("chief", "chief", "id", "body", 100)?;
        Ok(())
    })?;
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&db)?;
    db.execute_batch(
        "INSERT INTO watch_set (recipient,name,command,cwd,every,state,added_by,added_at)
         VALUES ('chief','probe','true','/',10,'on','chief',100);
         DROP TABLE room_request;
         DROP TABLE roster_seat; PRAGMA user_version = 13;",
    )?;
    drop(db);
    assert!(store.read()?.roster().seats()?.is_empty());
    let roster = formation_store::decode(
        br#"{"version":2,"seats":[{"name":"chief","role":"chief","host":"headless"}],"routes":[]}"#,
    )?;
    store.write(|tx| tx.roster().replace(&roster))?;
    let snapshot = store.read()?;
    assert_eq!(snapshot.roster().seats()?.len(), 1);
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("chief")
    );
    assert_eq!(snapshot.messages().unread("chief")?[0].body, "body");
    assert_eq!(snapshot.watch().list()?.len(), 1);
    Ok(())
}

#[test]
fn upgrade_to_grant_preserves_room_records() -> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{
        GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, NewGrant,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let session = SessionId::try_new("grant-session")?;
    let roster = formation_store::decode(
        br#"{"version":2,"seats":[{"name":"chief","role":"chief","host":"headless"}],"routes":[]}"#,
    )?;
    store.write(|tx| {
        tx.seats().bind("chief", Some(&session))?;
        tx.roster().replace(&roster)?;
        tx.messages().insert("chief", "chief", "id", "body", 100)?;
        Ok(())
    })?;
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&db)?;
    db.execute_batch(
        "DROP TABLE room_request;
         DROP TABLE room_grant; PRAGMA user_version = 14;",
    )?;
    drop(db);

    assert!(store.read()?.grants().active()?.is_empty());
    let inserted = store.write(|tx| {
        tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Rank,
            target: "chief",
            class: "direction",
            workspace: "all",
            limit: Some("reversible settings"),
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "advisor chat 12:00",
            entered_by: None,
            entered_at: 200,
            entered_at_ns: 0,
        })
    })?;
    assert_eq!(inserted.id, 1);

    let snapshot = store.read()?;
    assert_eq!(snapshot.grants().active()?.len(), 1);
    assert_eq!(snapshot.roster().seats()?.len(), 1);
    assert_eq!(
        snapshot.seats().by_session(&session)?.as_deref(),
        Some("chief")
    );
    assert_eq!(snapshot.messages().unread("chief")?[0].body, "body");
    Ok(())
}

#[test]
fn upgrade_to_request_preserves_room_records() -> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{Request, RequestOption, RequestState};

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let roster = formation_store::decode(
        br#"{"version":2,"seats":[{"name":"chief","role":"chief","host":"headless"}],"routes":[]}"#,
    )?;
    store.write(|tx| {
        tx.seats().bind("chief", None)?;
        tx.roster().replace(&roster)?;
        tx.messages().insert("chief", "chief", "id", "body", 100)?;
        Ok(())
    })?;

    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&db)?;
    db.execute_batch("DROP TABLE room_request; PRAGMA user_version = 15;")?;
    let snapshot = store.read()?;
    assert!(snapshot.requests().list()?.is_empty());
    assert!(snapshot.requests().get("req-trial-new")?.is_none());
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        15
    );
    drop(snapshot);
    drop(db);

    let now = time::OffsetDateTime::from_unix_timestamp_nanos(120_000_000_001)?;
    let request = Request {
        id: "req-trial-new".to_owned(),
        asker: "chief".to_owned(),
        class: "design".to_owned(),
        workspace: "all".to_owned(),
        binds: vec!["all".to_owned()],
        record: "change".to_owned(),
        ask: "Make the change?".to_owned(),
        options: vec![
            RequestOption {
                label: "a".to_owned(),
                text: "Proceed".to_owned(),
            },
            RequestOption {
                label: "b".to_owned(),
                text: "Wait".to_owned(),
            },
        ],
        recommendation: "a".to_owned(),
        blocking: false,
        opened_at: now,
        updated_at: now,
        state: RequestState::Open { holder: None },
        advice: Vec::new(),
        overturned: Vec::new(),
    };
    store.write(|tx| tx.requests().insert(&request))?;

    let snapshot = store.read()?;
    let requests = snapshot.requests().list()?;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].opened_at, now);
    assert_eq!(requests[0].id, request.id);
    assert!(matches!(
        requests[0].state,
        RequestState::Open { holder: None }
    ));
    assert_eq!(snapshot.roster().seats()?.len(), 1);
    assert_eq!(snapshot.messages().unread("chief")?[0].body, "body");
    Ok(())
}

#[test]
fn request_history_upgrade_reads_version_sixteen_before_and_after_write()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|_| Ok(()))?;
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_roster_details(&db)?;
    db.execute_batch("ALTER TABLE room_request DROP COLUMN overturned; PRAGMA user_version = 16;")?;
    drop(db);
    assert!(store.read()?.requests().list()?.is_empty());
    store.write(|_| Ok(()))?;
    assert!(store.read()?.requests().list()?.is_empty());
    Ok(())
}

#[test]
fn room_close_upgrades_version_eighteen_after_reading_it_as_active()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|tx| {
        tx.seats().bind("chief", None)?;
        tx.roster().stamp(200, Some("chief"))
    })?;
    let path = root.path().join("inbox.sqlite3");
    let db = Connection::open(&path)?;
    drop_admiral(&db)?;
    db.execute_batch("DROP TABLE room_close; PRAGMA user_version = 18;")?;
    drop(db);
    // The old binary would have left its WAL companions in place.
    store.read()?;
    let before = std::fs::read(&path)?;
    {
        let snapshot = store.read_strict()?;
        assert_eq!(snapshot.closure()?, None);
        assert_eq!(
            snapshot.roster().application()?,
            Some((200, Some("chief".to_owned())))
        );
    }
    assert_eq!(before, std::fs::read(&path)?);
    store.write(|tx| tx.close_room(300, "chief"))?;
    let snapshot = store.read_strict()?;
    assert_eq!(snapshot.closure()?, Some((300, "chief".to_owned())));
    assert_eq!(snapshot.seats().names()?, ["admiral", "chief"]);
    Ok(())
}

#[test]
fn a_release_nineteen_room_gains_the_admiral_seat_on_its_next_write()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let session = SessionId::try_new("taken-admiral")?;
    store.write(|tx| {
        tx.seats().bind("chief", None)?;
        tx.messages().insert("chief", "chief", "note", "kept", 100)
    })?;
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_admiral(&db)?;
    // An earlier build let a session join under the name.
    db.execute_batch(
        "INSERT INTO seats (name, session_id, seen) VALUES ('admiral', 'taken-admiral', 150);
         PRAGMA user_version = 19;",
    )?;
    drop(db);
    assert_eq!(
        store.read()?.seats().by_session(&session)?.as_deref(),
        Some("admiral")
    );

    store.write(|_| Ok(()))?;
    let snapshot = store.read()?;
    assert_eq!(snapshot.seats().names()?, ["admiral", "chief"]);
    assert_eq!(snapshot.seats().by_session(&session)?, None);
    let admiral = snapshot.seats().presence()?;
    assert!(admiral.contains(&("admiral".to_owned(), 0)), "{admiral:?}");
    let kept = snapshot.messages().unread("chief")?;
    assert_eq!((kept[0].body.as_str(), kept[0].terminal), ("kept", false));
    Ok(())
}

#[test]
fn a_release_twenty_one_room_keeps_its_grants_as_the_rooms_own()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{
        GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, NewGrant,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|tx| {
        tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Rank,
            target: "chief",
            class: "direction",
            workspace: "all",
            limit: None,
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "advisor chat 12:00",
            entered_by: None,
            entered_at: 200,
            entered_at_ns: 0,
        })?;
        Ok(())
    })?;
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_house(&db)?;
    db.execute_batch("PRAGMA user_version = 21;")?;
    drop(db);

    let snapshot = store.read()?;
    let grants = snapshot.grants().active()?;
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].origin, GrantOrigin::Room);
    assert!(snapshot.grants().house_classes()?.is_empty());
    drop(snapshot);

    store.write(|tx| {
        tx.grants().replace_house_classes(&[])?;
        Ok(())
    })?;
    let grants = store.read()?.grants().active()?;
    assert_eq!(grants[0].origin, GrantOrigin::Room);
    Ok(())
}

#[test]
fn a_new_room_has_the_admiral_seat_from_the_start() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|_| Ok(()))?;
    let snapshot = store.read()?;
    assert_eq!(snapshot.seats().names()?, ["admiral"]);
    assert_eq!(
        snapshot.seats().by_session(&SessionId::try_new("any")?)?,
        None
    );
    Ok(())
}

#[test]
fn a_release_twenty_two_room_upgrades_for_request_mail_and_keeps_plain_mail()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|tx| {
        tx.seats().bind("chief", None)?;
        tx.messages()
            .insert("chief", "admiral", "plain-1", "Keep this mail", 100)
    })?;
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_request_mail(&db)?;
    db.execute_batch("PRAGMA user_version = 22;")?;
    drop(db);

    store.write(|tx| {
        let receipt =
            tx.messages()
                .insert("chief", "admiral", "req-1", "Request req-r-1 passed.", 101)?;
        tx.messages().mark_request(receipt, "req-r-1")?;
        assert_eq!(tx.messages().ack_request("admiral", "req-r-1")?, 1);
        Ok(())
    })?;

    let unread = store.read()?.messages().unread("admiral")?;
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].id, "plain-1");
    Ok(())
}

#[test]
fn upgrade_admits_antigravity_without_granting_a_codex_wake()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let session = SessionId::try_new("receiver")?;
    store.write(|tx| {
        tx.seats().bind("captain", Some(&session))?;
        tx.seats().bind("chief", None)?;
        tx.seats().mark_hook(&session, HookProvider::Codex, false)?;
        Ok(())
    })?;

    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_rules(&connection)?;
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
    )?;
    assert!(
        connection
            .execute(
                "UPDATE seats SET hook_provider = 'antigravity' WHERE name = 'captain'",
                [],
            )
            .is_err(),
        "version 24 must refuse an antigravity hook provider"
    );
    drop(connection);

    let snapshot = store.read()?;
    assert_eq!(
        snapshot.seats().idle_codex("captain")?,
        Some(session.clone())
    );
    drop(snapshot);
    let still_old = Connection::open(root.path().join("inbox.sqlite3"))?;
    assert_eq!(
        still_old.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        24
    );
    drop(still_old);

    assert!(store.write(|tx| {
        tx.seats()
            .mark_hook(&session, HookProvider::Antigravity, false)
    })?);
    assert_eq!(store.read()?.seats().idle_codex("captain")?, None);
    assert!(!store.write(|tx| tx.seats().claim_codex_wake("captain", &session))?);

    let connection = Connection::open(root.path().join("inbox.sqlite3"))?;
    let provider: String = connection.query_row(
        "SELECT hook_provider FROM seats WHERE name = 'captain'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(provider, "antigravity");
    assert!(connection.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))? >= 25);
    Ok(())
}

#[test]
fn a_release_twenty_five_room_upgrades_for_rules_and_keeps_grants()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{
        GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, HouseSubject, NewGrant, NewRule,
        RuleLifetime, RuleOrigin,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    store.write(|tx| {
        tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Rank,
            target: "chief",
            class: "direction",
            workspace: "all",
            limit: None,
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "advisor chat 12:00",
            entered_by: None,
            entered_at: 200,
            entered_at_ns: 0,
        })?;
        Ok(())
    })?;
    let db = Connection::open(root.path().join("inbox.sqlite3"))?;
    drop_rules(&db)?;
    db.execute_batch("PRAGMA user_version = 25;")?;
    drop(db);

    let snapshot = store.read()?;
    assert!(snapshot.rules().subjects()?.is_empty());
    assert!(snapshot.rules().active()?.is_empty());
    assert!(snapshot.rules().retired()?.is_empty());
    assert!(snapshot.rules().get("any")?.is_none());
    drop(snapshot);

    store.write(|tx| {
        tx.rules().replace_subjects(&[HouseSubject {
            name: "drain".to_owned(),
            covers: "Starting and winding down drains".to_owned(),
        }])?;
        tx.rules().replace_house_rules(
            &[NewRule {
                id: "admiral-starts-drains",
                rule: "The admiral starts drains.",
                to: &["captain".to_owned()],
                workspaces: &["all".to_owned()],
                about: &["drain".to_owned()],
                source: "chat 2026-12-07",
                supersedes: &[],
                instead_of: &[],
                beside: &[],
                enforced_by: None,
                lifetime: RuleLifetime::Standing,
                origin: RuleOrigin::House,
                entered_by: Some("0-chief"),
                entered_at: 300,
                entered_at_ns: 0,
            }],
            Some("0-chief"),
            300,
        )?;
        Ok(())
    })?;

    let snapshot = store.read()?;
    assert_eq!(snapshot.grants().active()?.len(), 1);
    assert_eq!(snapshot.rules().subjects()?.len(), 1);
    let active = snapshot.rules().active()?;
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "admiral-starts-drains");
    assert_eq!(
        snapshot
            .rules()
            .get("admiral-starts-drains")?
            .map(|rule| rule.id),
        Some("admiral-starts-drains".to_owned())
    );
    Ok(())
}

#[test]
fn a_release_twenty_six_room_reads_without_migrating_card_tables()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let roster = formation_store::decode(
        br#"{
        "version":2, "routes":[],
        "seats":[{"name":"chief","role":"chief","host":"headless","model":"opus"}]
    }"#,
    )?;
    store.write(|tx| tx.roster().apply(&roster, 500, Some("chief")))?;

    let path = root.path().join("inbox.sqlite3");
    let db = Connection::open(&path)?;
    drop_cards(&db)?;
    db.execute_batch("PRAGMA user_version = 26;")?;
    drop(db);
    let before = std::fs::read(&path)?;
    let snapshot = store.read()?;
    assert!(snapshot.cards().get("chief")?.is_none());
    let seats = snapshot.roster().seats()?;
    assert_eq!(seats[0].model.as_deref(), Some("opus"));
    assert_eq!(snapshot.roster().card_context(&seats[0])?.version, None);
    assert_eq!(
        snapshot.roster().application()?,
        Some((500, Some("chief".to_owned())))
    );
    drop(snapshot);
    assert_eq!(std::fs::read(&path)?, before);

    store.write(|_| Ok(()))?;
    let snapshot = store.read()?;
    assert_eq!(snapshot.roster().card_context(&seats[0])?.version, None);
    assert!(snapshot.cards().get("chief")?.is_none());
    Ok(())
}

#[test]
fn a_release_twenty_seven_request_reads_as_binding_its_own_workspace()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{Request, RequestOption, RequestState};

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let now = time::OffsetDateTime::from_unix_timestamp_nanos(120_000_000_001)?;
    let legacy = Request {
        id: "req-trial-old".to_owned(),
        asker: "app-capt".to_owned(),
        class: "design".to_owned(),
        workspace: "app".to_owned(),
        binds: vec!["app".to_owned()],
        record: "task-1".to_owned(),
        ask: "Ship it?".to_owned(),
        options: vec![
            RequestOption {
                label: "a".to_owned(),
                text: "Yes".to_owned(),
            },
            RequestOption {
                label: "b".to_owned(),
                text: "No".to_owned(),
            },
        ],
        recommendation: "a".to_owned(),
        blocking: false,
        opened_at: now,
        updated_at: now,
        state: RequestState::Open {
            holder: Some("chief".to_owned()),
        },
        advice: Vec::new(),
        overturned: Vec::new(),
    };
    store.write(|tx| tx.requests().insert(&legacy))?;

    let path = root.path().join("inbox.sqlite3");
    let db = Connection::open(&path)?;
    drop_request_binds(&db)?;
    db.execute_batch("PRAGMA user_version = 27;")?;
    drop(db);

    // Read-only access at version 27 does not migrate and defaults binds to [workspace].
    let before = std::fs::read(&path)?;
    let snapshot = store.read()?;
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

    // A write migrates to version 28: the pre-existing row keeps its default binding,
    // and a new request stores multiple bound workspaces.
    let multi = Request {
        id: "req-trial-new".to_owned(),
        binds: vec!["app".to_owned(), "web".to_owned()],
        ..legacy
    };
    store.write(|tx| tx.requests().insert(&multi))?;

    let snapshot = store.read()?;
    assert_eq!(
        snapshot
            .requests()
            .get("req-trial-old")?
            .ok_or("missing legacy request after upgrade")?
            .binds,
        ["app"]
    );
    assert_eq!(
        snapshot
            .requests()
            .get("req-trial-new")?
            .ok_or("missing new request")?
            .binds,
        ["app", "web"]
    );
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
    assert!(
        !serde_json::to_string(&old)?.contains("workspaces"),
        "a single-workspace settlement keeps its stored shape"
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
fn a_release_twenty_eight_room_reads_without_migrating_and_backfills_seat_workspaces()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    let roster = formation_store::decode(
        br#"{
            "version": 3,
            "seats": [
                {"name": "chief", "role": "chief", "host": "headless"},
                {"name": "orbit-capt", "role": "captain", "host": "headless", "workspace": "orbit"}
            ],
            "routes": []
        }"#,
    )?;
    store.write(|tx| tx.roster().apply(&roster, 500, Some("chief")))?;

    let path = root.path().join("inbox.sqlite3");
    let db = Connection::open(&path)?;
    drop_procedures(&db)?;
    db.execute_batch("PRAGMA user_version = 28;")?;
    drop(db);

    // Read-only access at version 28 does not migrate and preserves the single-workspace
    // roster view.
    let before = std::fs::read(&path)?;
    let snapshot = store.read()?;
    let seats = snapshot.roster().seats()?;
    assert_eq!(seats.len(), 2);
    assert_eq!(seats[1].name, "orbit-capt");
    assert_eq!(seats[1].workspaces, ["orbit"]);
    drop(snapshot);
    assert_eq!(std::fs::read(&path)?, before);

    // Next write upgrades to version 30+ and backfills `roster_seat_workspace` from `roster_seat`.
    store.write(|_| Ok(()))?;
    let upgraded = store.read()?;
    let seats_after = upgraded.roster().seats()?;
    assert_eq!(seats_after[1].workspaces, ["orbit"]);
    Ok(())
}

fn populate_divided_room_fixture(
    store: &Store,
    close_at: Option<i64>,
) -> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{
        GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, NewGrant, Request, RequestAdvice,
        RequestOption, RequestSettlement, RequestState,
    };

    let roster = formation_store::decode(
        br#"{
            "version": 3,
            "seats": [
                {"name": "0-chief-core", "role": "chief",
                 "host": "claude-desktop", "workspace": "hq"},
                {"name": "0-chief-web", "role": "chief",
                 "host": "codex-desktop", "workspace": "hq"},
                {"name": "0-aide", "role": "aide",
                 "host": "headless", "reports_to": "0-chief-core"},
                {"name": "arch-adv", "role": "advisor",
                 "host": "claude-desktop", "reports_to": "0-chief-core"},
                {"name": "orbit-capt", "role": "captain",
                 "host": "codex-desktop", "workspace": "orbit", "reports_to": "0-chief-core"},
                {"name": "orbit-sgt", "role": "sergeant",
                 "host": "headless", "workspace": "orbit", "reports_to": "orbit-capt"},
                {"name": "scribe-capt", "role": "captain",
                 "host": "codex-desktop", "workspace": "scribe", "reports_to": "0-chief-core"},
                {"name": "site-capt", "role": "captain",
                 "host": "claude-desktop", "workspace": "site", "reports_to": "0-chief-web"}
            ],
            "routes": [
                {"from": "orbit-capt", "to": "0-chief-core"},
                {"from": "site-capt", "to": "0-chief-web"}
            ]
        }"#,
    )?;
    let opened = time::OffsetDateTime::from_unix_timestamp_nanos(500_000_000_001)?;
    let settled_at = time::OffsetDateTime::from_unix_timestamp_nanos(600_000_000_001)?;
    let open_request = Request {
        id: "req-div-open".to_owned(),
        asker: "orbit-capt".to_owned(),
        class: "direction".to_owned(),
        workspace: "orbit".to_owned(),
        binds: vec!["orbit".to_owned(), "scribe".to_owned()],
        record: "task-101".to_owned(),
        ask: "Approve cross-repo schema prep?".to_owned(),
        options: vec![
            RequestOption {
                label: "a".to_owned(),
                text: "Proceed".to_owned(),
            },
            RequestOption {
                label: "b".to_owned(),
                text: "Hold".to_owned(),
            },
        ],
        recommendation: "a".to_owned(),
        blocking: true,
        opened_at: opened,
        updated_at: opened,
        state: RequestState::Open {
            holder: Some("0-chief-core".to_owned()),
        },
        advice: vec![RequestAdvice {
            seat: "arch-adv".to_owned(),
            option: "a".to_owned(),
            note: Some("Keep append-only migrations.".to_owned()),
            at: opened,
        }],
        overturned: Vec::new(),
    };
    let settled_request = Request {
        id: "req-div-settled".to_owned(),
        asker: "site-capt".to_owned(),
        class: "staffing".to_owned(),
        workspace: "site".to_owned(),
        binds: vec!["site".to_owned()],
        record: "task-102".to_owned(),
        ask: "Pause site drain?".to_owned(),
        options: vec![
            RequestOption {
                label: "a".to_owned(),
                text: "Pause".to_owned(),
            },
            RequestOption {
                label: "b".to_owned(),
                text: "Continue".to_owned(),
            },
        ],
        recommendation: "a".to_owned(),
        blocking: false,
        opened_at: opened,
        updated_at: settled_at,
        state: RequestState::Settled(RequestSettlement {
            option: "a".to_owned(),
            seat: "0-chief-web".to_owned(),
            grant_id: Some(1),
            limit: Some("reversible".to_owned()),
            workspaces: Vec::new(),
            note: Some("paused cleanly".to_owned()),
            source: None,
            entered_by: None,
            terminal: false,
            at: settled_at,
        }),
        advice: Vec::new(),
        overturned: Vec::new(),
    };

    store.write(|tx| {
        tx.seats().bind("0-chief-core", None)?;
        tx.seats().bind("0-chief-web", None)?;
        tx.seats().bind("orbit-capt", None)?;
        tx.seats().bind("site-capt", None)?;
        tx.roster().apply(&roster, 400, Some("0-chief-core"))?;
        tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Rank,
            target: "chief",
            class: "direction",
            workspace: "orbit",
            limit: Some("reversible"),
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "opening chat",
            entered_by: Some("admiral"),
            entered_at: 410,
            entered_at_ns: 0,
        })?;
        tx.grants().insert(&NewGrant {
            effect: GrantEffect::Withhold,
            target_kind: GrantTargetKind::Seat,
            target: "site-capt",
            class: "merge",
            workspace: "site",
            limit: None,
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "opening chat",
            entered_by: Some("admiral"),
            entered_at: 411,
            entered_at_ns: 0,
        })?;
        tx.requests().insert(&open_request)?;
        tx.requests().insert(&settled_request)?;
        let first = tx.messages().insert(
            "orbit-capt",
            "0-chief-core",
            "m-1",
            "Core division ready.",
            510,
        )?;
        tx.messages().mark_request(first, "req-div-open")?;
        let reply =
            tx.messages()
                .insert("0-chief-core", "orbit-capt", "m-2", "Acknowledged.", 520)?;
        tx.messages().mark_reply(reply, first)?;
        tx.messages().ack("0-chief-core", first)?;
        if let Some(at) = close_at {
            tx.close_room(at, "0-chief-core")?;
        }
        Ok(())
    })?;
    Ok(())
}

#[test]
fn a_pre_change_divided_room_fixture_preserves_labels_grants_decisions_mail_and_close_state()
-> Result<(), Box<dyn std::error::Error>> {
    use formation_store::contract::{GrantEffect, RequestState, StoreFormat};

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;
    populate_divided_room_fixture(&store, Some(900))?;

    // Rewind the fixture to the exact pre-change release 32 schema (no group tables).
    let path = root.path().join("inbox.sqlite3");
    let db = Connection::open(&path)?;
    drop_groups(&db)?;
    db.execute_batch("PRAGMA user_version = 32;")?;
    drop(db);

    // Ensure WAL sidecars exist so read_strict succeeds without touching bytes.
    store.read()?;
    let before = std::fs::read(&path)?;

    let snapshot = store.read_strict()?;
    assert_eq!(snapshot.group().record()?, None);
    assert!(snapshot.group().history()?.is_empty());
    assert_eq!(
        snapshot.group().store_format()?,
        StoreFormat::LegacyRoom {
            schema_version: 32,
            closed: Some((900, "0-chief-core".to_owned())),
        }
    );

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

    let grants = snapshot.grants().active()?;
    assert_eq!(grants.len(), 2);
    assert_eq!(grants[0].effect, GrantEffect::Grant);
    assert_eq!(grants[0].target, "chief");
    assert_eq!(grants[1].effect, GrantEffect::Withhold);
    assert_eq!(grants[1].target, "site-capt");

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

    let unread = snapshot.messages().unread("orbit-capt")?;
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].body, "Acknowledged.");
    assert_eq!(snapshot.closure()?, Some((900, "0-chief-core".to_owned())));
    drop(snapshot);

    // Read-only access never migrates the pre-change divided room.
    assert_eq!(std::fs::read(&path)?, before);
    let verify = Connection::open(&path)?;
    assert_eq!(
        verify.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        32
    );
    Ok(())
}

#[test]
fn an_active_legacy_divided_room_finishes_and_refuses_in_place_conversion()
-> Result<(), Box<dyn std::error::Error>> {
    use cw_base::Kind;
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupId, GroupIdentityRequest, OpenGroup, OpeningAttempt,
        RequestSettlement, RequestState, StoreFormat,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let rooms = root.path().join("rooms");
    let attempts = root.path().join("attempts");
    let room_root = rooms.join("legacy-div");
    let store = Store::create(&room_root)?;
    populate_divided_room_fixture(&store, None)?;

    let path = room_root.join("inbox.sqlite3");
    let db = Connection::open(&path)?;
    drop_groups(&db)?;
    db.execute_batch("PRAGMA user_version = 32;")?;
    drop(db);

    // Attempting to open a versioned group over an active legacy room is refused without
    // migrating or altering the legacy room.
    let legacy_id = GroupId::try_new("legacy-div")?;
    let attempt = OpeningAttempt::try_new("convert-attempt")?;
    let open_req = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Scribe(&legacy_id),
        title: Some("illegal conversion"),
        actor: Some("0-colonel"),
        reason: "must not convert in place",
        at: 950,
        affected_ids: &[],
        evidence_refs: &[],
    };
    let convert_err = Store::open_group(&rooms, &attempts, &open_req)
        .err()
        .ok_or("converting active legacy room via open_group should fail")?;
    assert_eq!(convert_err.kind(), Kind::Refused);
    assert_eq!(convert_err.code(), "legacy_room_conversion_refused");

    // Pre-change binary (32 migrations) can still write after the new binary read the room.
    cw_sqlite::Db::new(&path, PRE_CHANGE_SCHEMA_STEPS).write(|tx| {
        tx.execute(
            "INSERT INTO messages(sender, recipient, id, body, ack, sent)
             VALUES ('0-chief-web', 'site-capt', 'm-old-writer', 'Finish site.', 0, 960)",
            [],
        )
        .map_err(|err| cw_sqlite::Error::sqlite("insert legacy mail", &path, err))?;
        Ok::<(), cw_sqlite::Error>(())
    })?;

    // The active legacy room can also finish through the new binary's legacy write contract.
    let settled_at = time::OffsetDateTime::from_unix_timestamp_nanos(980_000_000_001)?;
    store.write(|tx| {
        let Some(mut req) = tx.requests().get("req-div-open")? else {
            return Err(cw_base::Error::new(
                Kind::NotFound,
                "missing",
                std::io::Error::other("missing open request"),
            ));
        };
        req.updated_at = settled_at;
        req.state = RequestState::Settled(RequestSettlement {
            option: "a".to_owned(),
            seat: "0-chief-core".to_owned(),
            grant_id: Some(1),
            limit: Some("reversible".to_owned()),
            workspaces: Vec::new(),
            note: Some("approved before close".to_owned()),
            source: None,
            entered_by: None,
            terminal: false,
            at: settled_at,
        });
        tx.requests().update(&req)?;
        tx.messages()
            .insert("0-chief-core", "admiral", "m-close", "Shift complete.", 990)?;
        tx.close_room(1000, "0-chief-core")?;
        Ok(())
    })?;

    // Even after upgrading to version 33, the finished room stays a legacy room and still refuses
    // in-place conversion into a versioned group.
    let direct_convert = store
        .write_group(|tx| tx.group().open(&open_req))
        .err()
        .ok_or("converting upgraded legacy room should fail")?;
    assert_eq!(direct_convert.kind(), Kind::Refused);
    assert_eq!(direct_convert.code(), "legacy_room_conversion_refused");

    let snap = store.read()?;
    assert_eq!(snap.group().record()?, None);
    assert_eq!(
        snap.group().store_format()?,
        StoreFormat::LegacyRoom {
            schema_version: 33,
            closed: Some((1000, "0-chief-core".to_owned())),
        }
    );
    assert_eq!(snap.messages().unread("site-capt")?.len(), 1);
    assert_eq!(snap.messages().unread("admiral")?.len(), 1);
    assert!(matches!(
        snap.requests()
            .get("req-div-open")?
            .ok_or("missing settled request")?
            .state,
        RequestState::Settled(_)
    ));
    Ok(())
}

#[test]
fn write_group_open_refuses_legacy_room_without_migrating_user_version()
-> Result<(), Box<dyn std::error::Error>> {
    use cw_base::Kind;
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupId, GroupIdentityRequest, OpenGroup, OpeningAttempt,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let room_root = root.path().join("rooms").join("legacy-direct");
    let store = Store::create(&room_root)?;
    populate_divided_room_fixture(&store, None)?;

    let path = room_root.join("inbox.sqlite3");
    let db = Connection::open(&path)?;
    drop_groups(&db)?;
    db.execute_batch("PRAGMA user_version = 32;")?;
    drop(db);

    let legacy_id = GroupId::try_new("legacy-direct")?;
    let attempt = OpeningAttempt::try_new("direct-convert-attempt")?;
    let open_req = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Scribe(&legacy_id),
        title: Some("illegal direct conversion"),
        actor: Some("0-colonel"),
        reason: "must not migrate or convert in place",
        at: 950,
        affected_ids: &[],
        evidence_refs: &[],
    };

    // Call write_group directly without going through open_group or read first.
    let err = store
        .write_group(|tx| tx.group().open(&open_req))
        .err()
        .ok_or("direct write_group open on v32 legacy room should fail")?;
    assert_eq!(err.kind(), Kind::Refused);
    assert_eq!(err.code(), "legacy_room_conversion_refused");

    let verify = Connection::open(&path)?;
    assert_eq!(
        verify.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
        32
    );
    let group_tables: u32 = verify.query_row(
        "SELECT COUNT(*) FROM sqlite_master
         WHERE type = 'table' AND name IN ('group_record', 'group_history')",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(group_tables, 0);
    drop(verify);

    // Pre-change binary (32 migrations) can still write after direct write_group refusal.
    cw_sqlite::Db::new(&path, PRE_CHANGE_SCHEMA_STEPS).write(|tx| {
        tx.execute(
            "INSERT INTO messages(sender, recipient, id, body, ack, sent)
             VALUES ('0-chief-web', 'site-capt', 'm-old-writer-direct', 'Still active.', 0, 960)",
            [],
        )
        .map_err(|err| cw_sqlite::Error::sqlite("insert legacy mail", &path, err))?;
        Ok::<(), cw_sqlite::Error>(())
    })?;

    assert_eq!(store.read()?.messages().unread("site-capt")?.len(), 1);
    Ok(())
}

#[test]
fn a_room_holding_only_house_or_participant_rows_refuses_in_place_conversion()
-> Result<(), Box<dyn std::error::Error>> {
    use cw_base::Kind;
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupId, GroupIdentityRequest, HouseClass, HouseSubject, OpenGroup,
        OpeningAttempt,
    };

    // Each table below starts empty on migration and is written independently,
    // so a row in any one of them is the room's only legacy state.
    for (label, id_text) in [
        ("house catalog", "legacy-only-house-catalog"),
        ("house subject", "legacy-only-house-subject"),
        ("watch participant", "legacy-only-watch-participant"),
    ] {
        let root = cw_testkit::TempRoot::new("FORMATION")?;
        let rooms = root.path().join("rooms");
        let attempts = root.path().join("attempts");
        let room_root = rooms.join(id_text);
        let store = Store::create(&room_root)?;
        if label == "house catalog" {
            store.write(|tx| {
                tx.grants().replace_house_classes(&[HouseClass {
                    name: "custom".to_owned(),
                    covers: "Test decisions".to_owned(),
                    holder: "chief".to_owned(),
                    note: None,
                }])
            })?;
        } else if label == "house subject" {
            store.write(|tx| {
                tx.rules().replace_subjects(&[HouseSubject {
                    name: "drain".to_owned(),
                    covers: "Starting and winding down drains".to_owned(),
                }])
            })?;
        } else {
            store.write(|tx| {
                tx.watch_reader()
                    .register("admiral", 1, 100, 145)
                    .map(|_| ())
            })?;
        }
        drop(store);

        let path = room_root.join("inbox.sqlite3");
        let db = Connection::open(&path)?;
        drop_groups(&db)?;
        db.execute_batch("PRAGMA user_version = 32;")?;
        drop(db);

        let id = GroupId::try_new(id_text)?;
        let attempt = OpeningAttempt::try_new("convert-attempt")?;
        let open_req = OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt,
            identity: GroupIdentityRequest::Scribe(&id),
            title: Some("illegal conversion"),
            actor: Some("0-colonel"),
            reason: "must not convert in place",
            at: 950,
            affected_ids: &[],
            evidence_refs: &[],
        };
        let convert_err = Store::open_group(&rooms, &attempts, &open_req)
            .err()
            .ok_or_else(|| format!("{label}-only room must refuse open_group conversion"))?;
        assert_eq!(convert_err.kind(), Kind::Refused, "{label}");
        assert_eq!(
            convert_err.code(),
            "legacy_room_conversion_refused",
            "{label}"
        );

        let store = Store::open(&room_root)?;
        let direct_err = store
            .write_group(|tx| tx.group().open(&open_req))
            .err()
            .ok_or_else(|| format!("{label}-only room must refuse GroupMut::open"))?;
        assert_eq!(direct_err.kind(), Kind::Refused, "{label}");
        assert_eq!(
            direct_err.code(),
            "legacy_room_conversion_refused",
            "{label}"
        );
        let verify = Connection::open(&path)?;
        assert_eq!(
            verify.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?,
            32,
            "{label}"
        );
    }
    Ok(())
}

#[test]
fn legacy_clients_and_legacy_room_writes_cannot_mutate_a_new_group()
-> Result<(), Box<dyn std::error::Error>> {
    use cw_base::Kind;
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupId, GroupIdentityRequest, GroupLifecycle, OpenGroup,
        OpeningAttempt,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let rooms = root.path().join("rooms");
    let attempts = root.path().join("attempts");
    let id = GroupId::try_new("g-23")?;
    let attempt = OpeningAttempt::try_new("open-g23")?;

    let (store, outcome) = Store::open_group(
        &rooms,
        &attempts,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt,
            identity: GroupIdentityRequest::Scribe(&id),
            title: Some("platoon group"),
            actor: Some("0-colonel"),
            reason: "open new group",
            at: 500,
            affected_ids: &["g-23".to_owned()],
            evidence_refs: &[],
        },
    )?;
    let initial = outcome.into_record();
    let db_path = rooms.join("g-23").join("inbox.sqlite3");

    // Pre-change binary (32 schema steps) cannot read, preflight or write the new group store.
    let old_client = cw_sqlite::Db::new(&db_path, PRE_CHANGE_SCHEMA_STEPS);
    assert!(matches!(
        old_client.write(|_| Ok::<(), cw_sqlite::Error>(())),
        Err(cw_sqlite::Error::Incompatible {
            found: 33,
            supported: 32,
            ..
        })
    ));
    assert!(matches!(
        old_client.read(),
        Err(cw_sqlite::Error::Incompatible {
            found: 33,
            supported: 32,
            ..
        })
    ));
    assert!(matches!(
        old_client.preflight(),
        Err(cw_sqlite::Error::Incompatible {
            found: 33,
            supported: 32,
            ..
        })
    ));

    // Legacy room write paths in the current binary are fenced against the versioned group.
    let mail_err = store
        .write(|tx| {
            tx.messages()
                .insert("0-chief", "admiral", "legacy-1", "must fail", 510)
        })
        .err()
        .ok_or("legacy Store::write mail must be fenced")?;
    assert_eq!(mail_err.kind(), Kind::Refused);
    assert_eq!(mail_err.code(), "legacy_write_fenced");

    let roster = formation_store::decode(
        br#"{"version":2,"seats":[{"name":"chief","role":"chief","host":"headless"}],"routes":[]}"#,
    )?;
    let roster_err = store
        .write(|tx| tx.roster().apply(&roster, 520, Some("chief")))
        .err()
        .ok_or("legacy Store::write roster must be fenced")?;
    assert_eq!(roster_err.kind(), Kind::Refused);
    assert_eq!(roster_err.code(), "legacy_write_fenced");

    let close_err = store
        .write(|tx| tx.close_room(530, "chief"))
        .err()
        .ok_or("legacy Store::write close_room must be fenced")?;
    assert_eq!(close_err.kind(), Kind::Refused);
    assert_eq!(close_err.code(), "legacy_write_fenced");

    let group_close_room_err = store
        .write_group(|tx| tx.close_room(540, "0-colonel"))
        .err()
        .ok_or("legacy Tx::close_room inside write_group must be fenced")?;
    assert_eq!(group_close_room_err.kind(), Kind::Refused);
    assert_eq!(group_close_room_err.code(), "legacy_write_fenced");

    // Restart and confirm the group snapshot and room tables remain completely untouched.
    drop(store);
    let reopened = Store::open(&rooms.join("g-23"))?;
    let snap = reopened.read()?;
    assert_eq!(snap.group().record()?, Some(initial));
    assert_eq!(snap.group().history()?.len(), 1);
    assert_eq!(snap.closure()?, None);
    assert!(snap.roster().seats()?.is_empty());
    assert!(snap.messages().unread("admiral")?.is_empty());
    assert_eq!(
        snap.group().record()?.map(|record| record.lifecycle),
        Some(GroupLifecycle::Active)
    );
    Ok(())
}

#[test]
fn unsupported_stored_format_and_schema_versions_leave_last_valid_snapshot_intact()
-> Result<(), Box<dyn std::error::Error>> {
    use cw_base::Kind;
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupChangeKind, GroupId, GroupIdentityRequest, GroupUpdate,
        OpenGroup, OpeningAttempt,
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let rooms = root.path().join("rooms");
    let attempts = root.path().join("attempts");
    let id = GroupId::try_new("g-99")?;
    let attempt = OpeningAttempt::try_new("open-g99")?;

    let (store, _) = Store::open_group(
        &rooms,
        &attempts,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt,
            identity: GroupIdentityRequest::Scribe(&id),
            title: Some("valid snapshot"),
            actor: Some("0-colonel"),
            reason: "open",
            at: 100,
            affected_ids: &[],
            evidence_refs: &[],
        },
    )?;
    let rev2 = store.write_group(|tx| {
        tx.group().update(&GroupUpdate {
            expected_revision: 1,
            kind: GroupChangeKind::Update,
            title: Some(Some("last valid snapshot")),
            actor: Some("0-colonel"),
            reason: "checkpoint",
            at: 110,
            affected_ids: &["g-99".to_owned()],
            evidence_refs: &[],
        })
    })?;
    drop(store);

    let db_path = rooms.join("g-99").join("inbox.sqlite3");

    // Simulate a future stored group format_version = 99 at the same SQLite user_version.
    let conn = Connection::open(&db_path)?;
    conn.execute(
        "UPDATE group_record SET format_version = 99 WHERE singleton = 1",
        [],
    )?;
    drop(conn);

    let reopened = Store::open(&rooms.join("g-99"))?;
    let read_err = reopened
        .read()?
        .group()
        .record()
        .err()
        .ok_or("unsupported stored format_version must fail read")?;
    assert_eq!(read_err.kind(), Kind::Incompatible);
    assert_eq!(read_err.code(), "unsupported_group_format");

    let history_err = reopened
        .read()?
        .group()
        .history()
        .err()
        .ok_or("unsupported stored format_version must fail history read")?;
    assert_eq!(history_err.kind(), Kind::Incompatible);

    let write_group_err = reopened
        .write_group(|tx| {
            tx.group().update(&GroupUpdate {
                expected_revision: 2,
                kind: GroupChangeKind::Update,
                title: Some(Some("should not write")),
                actor: Some("0-colonel"),
                reason: "must fail",
                at: 120,
                affected_ids: &[],
                evidence_refs: &[],
            })
        })
        .err()
        .ok_or("unsupported stored format_version must fail write_group")?;
    assert_eq!(write_group_err.kind(), Kind::Incompatible);
    assert_eq!(write_group_err.code(), "unsupported_group_format");

    let write_legacy_err = reopened
        .write(|_| Ok(()))
        .err()
        .ok_or("unsupported stored format_version must fail legacy write")?;
    assert_eq!(write_legacy_err.kind(), Kind::Incompatible);
    drop(reopened);

    // Restoring format_version = 2 proves none of the rejected operations altered the snapshot.
    let conn = Connection::open(&db_path)?;
    conn.execute(
        "UPDATE group_record SET format_version = 2 WHERE singleton = 1",
        [],
    )?;
    drop(conn);

    let verified = Store::open(&rooms.join("g-99"))?;
    assert_eq!(verified.read()?.group().record()?, Some(rev2.clone()));
    assert_eq!(verified.read()?.group().history()?.len(), 2);
    drop(verified);

    // Simulate a future SQLite schema user_version = 99.
    let conn = Connection::open(&db_path)?;
    conn.execute_batch("PRAGMA user_version = 99;")?;
    drop(conn);

    let future_store = Store::open(&rooms.join("g-99"))?;
    assert_eq!(
        future_store
            .read()
            .err()
            .ok_or("future user_version must fail read")?
            .kind(),
        Kind::Incompatible
    );
    assert_eq!(
        future_store
            .write_group(|_| Ok(()))
            .err()
            .ok_or("future user_version must fail write_group")?
            .kind(),
        Kind::Incompatible
    );
    drop(future_store);

    // Restoring user_version = 33 proves the snapshot remained intact across restart.
    let conn = Connection::open(&db_path)?;
    conn.execute_batch("PRAGMA user_version = 33;")?;
    drop(conn);
    let intact = Store::open(&rooms.join("g-99"))?;
    assert_eq!(intact.read()?.group().record()?, Some(rev2));
    assert_eq!(intact.read()?.group().history()?.len(), 2);
    Ok(())
}
