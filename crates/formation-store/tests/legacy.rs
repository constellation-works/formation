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

/// Undo the procedure and roster-seat-workspace steps, so the file matches release 28's schema.
fn drop_procedures(connection: &Connection) -> cw_sqlite::rusqlite::Result<()> {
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

    // Read-only access at version 28 does not migrate, returns empty procedures and preserves
    // the single-workspace roster view.
    let before = std::fs::read(&path)?;
    let snapshot = store.read()?;
    assert!(snapshot.procedures().latest_catalog()?.is_none());
    assert!(snapshot.procedures().active_steps()?.is_empty());
    assert!(snapshot.procedures().active_bindings()?.is_empty());
    assert!(snapshot.procedures().handoffs()?.is_empty());
    let seats = snapshot.roster().seats()?;
    assert_eq!(seats.len(), 2);
    assert_eq!(seats[1].name, "orbit-capt");
    assert_eq!(seats[1].workspaces, ["orbit"]);
    drop(snapshot);
    assert_eq!(std::fs::read(&path)?, before);

    // Next write upgrades to version 30 and backfills `roster_seat_workspace` from `roster_seat`.
    store.write(|_| Ok(()))?;
    let upgraded = store.read()?;
    let seats_after = upgraded.roster().seats()?;
    assert_eq!(seats_after[1].workspaces, ["orbit"]);
    assert!(upgraded.procedures().active_steps()?.is_empty());
    Ok(())
}
