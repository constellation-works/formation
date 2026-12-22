//! Public import tests with disposable Formation homes and real SQLite commits.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up and verifies disposable historical files"
)]

use cw_sqlite::rusqlite::Connection;
use cw_testkit::TempRoot;
use formation_store::contract::import::ImportRoom;
use formation_store::contract::{ArtifactAccess, ArtifactAttribution, ArtifactId, GroupLifecycle};
use formation_store::{HomeStore, SessionId, Store};
use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

fn private_dir(path: &Path) -> TestResult {
    fs::create_dir(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn private_file(path: &Path, content: &[u8]) -> TestResult {
    fs::write(path, content)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

fn closed_fixture() -> Result<(TempRoot, PathBuf), Box<dyn Error>> {
    let fixture = TempRoot::new("FORMATION")?;
    let rooms = fixture.path().join("rooms");
    private_dir(&rooms)?;
    let source = rooms.join("old-room");
    private_dir(&source)?;
    let store = Store::open(&source).or_else(|_| Store::create(&source))?;
    store.write(|tx| {
        let session = SessionId::try_new("retired-original")
            .map_err(|error| cw_base::Error::new(cw_base::Kind::Usage, "session", error))?;
        tx.seats().bind("old-sgt", Some(&session))?;
        tx.messages()
            .insert("old-sgt", "chief", "before-wal", "Preserved", 10)?;
        tx.close_room(20, "chief")
    })?;
    private_dir(&source.join("seats"))?;
    let seat = source.join("seats/old-sgt");
    private_dir(&seat)?;
    private_file(&seat.join("review.log"), b"Verified evidence")?;
    private_file(&seat.join("mute"), b"historical only")?;
    Ok((fixture, source))
}

#[test]
fn import_preserves_wal_history_and_selected_original_evidence_across_restore() -> TestResult {
    let (fixture, source) = closed_fixture()?;
    let home = HomeStore::create(fixture.path())?;
    let database = source.join("inbox.sqlite3");
    // Keep a pre-change read transaction open so the subsequent committed mail only exists
    // in WAL when the import previews and copies it.
    let reader = Connection::open(&database)?;
    reader.execute_batch("BEGIN; SELECT count(*) FROM messages;")?;
    let writer = Connection::open(&database)?;
    writer.execute(
        "INSERT INTO messages(sender, recipient, id, body, sent, ack)
         VALUES ('chief', 'old-sgt', 'in-wal', 'Committed after reader', 11, 1)",
        [],
    )?;
    let preview = HomeStore::preview_room_import(fixture.path(), "old-room", 30)?;
    assert_eq!(preview.counts["messages"], 2);
    assert!(!home.db_path().exists());
    assert_eq!(preview.files.len(), 2);

    let selected = vec!["seats/old-sgt/review.log".to_owned()];
    let request = ImportRoom {
        room: "old-room",
        fingerprint: &preview.fingerprint,
        evidence: &selected,
        at: 31,
    };
    let manifest = home.import_room(&request)?;
    assert_eq!(home.import_room(&request)?, manifest);
    assert!(HomeStore::preview_room_import(fixture.path(), "old-room", 32)?.imported);
    assert_eq!(manifest.artifacts.len(), 1);
    let view = home.read()?;
    let group = view.group(&manifest.source.group)?;
    assert!(matches!(
        group.record().lifecycle,
        GroupLifecycle::Closed(_)
    ));
    assert!(group.grants().active()?.is_empty());
    assert!(
        view.session_route(&SessionId::try_new("retired-original")?)?
            .is_none()
    );
    let key = ArtifactId::try_new(manifest.artifacts["seats/old-sgt/review.log"].clone())?;
    let artifact = home.verify_artifact(&manifest.source.group, &key, ArtifactAccess::Operator)?;
    assert!(matches!(artifact.record.attribution,
        ArtifactAttribution::HistoricalImport { ref source_path, ref source_seat, .. }
        if source_path == "seats/old-sgt/review.log" && source_seat.as_deref() == Some("old-sgt")));
    assert!(source.join("seats/old-sgt/mute").is_file());

    let restored = fixture.path().join("restored");
    home.restore_imported_room(&manifest.source.group, &restored)?;
    let db = Connection::open(restored.join("inbox.sqlite3"))?;
    let ack: i64 = db.query_row("SELECT ack FROM messages WHERE id = 'in-wal'", [], |row| {
        row.get(0)
    })?;
    assert_eq!(ack, 1);
    assert_eq!(
        fs::read(restored.join("seats/old-sgt/mute"))?,
        b"historical only"
    );
    assert!(
        home.restore_imported_room(&manifest.source.group, &restored)
            .is_err()
    );
    // A normal full-home backup also keeps the archive and its private recovery tree.
    let backup = fixture.path().join("home-backup");
    let backed_up = home.backup_home(&backup, 33)?;
    assert_eq!(
        backed_up.imports.as_slice(),
        std::slice::from_ref(&manifest)
    );
    let restored_home = fixture.path().join("restored-home");
    HomeStore::restore_home(&backup, &restored_home)?;
    let recovered = HomeStore::open(&restored_home)?;
    assert_eq!(
        recovered
            .imported_room(&manifest)?
            .closure()?
            .map(|(at, _)| at),
        Some(20)
    );
    let recovered_room = fixture.path().join("recovered-room");
    recovered.restore_imported_room(&manifest.source.group, &recovered_room)?;
    assert_eq!(
        fs::read(recovered_room.join("seats/old-sgt/mute"))?,
        b"historical only"
    );
    Ok(())
}

#[test]
fn refuses_changed_input_writer_and_symlink_without_publishing_a_group() -> TestResult {
    let (fixture, source) = closed_fixture()?;
    let home = HomeStore::create(fixture.path())?;
    let preview = HomeStore::preview_room_import(fixture.path(), "old-room", 30)?;
    let request = ImportRoom {
        room: "old-room",
        fingerprint: &preview.fingerprint,
        evidence: &[],
        at: 31,
    };
    let writer = Connection::open(source.join("inbox.sqlite3"))?;
    writer.execute_batch("BEGIN IMMEDIATE")?;
    assert_eq!(
        home.import_room(&request).err().map(|error| error.code()),
        Some("room_import_refused")
    );
    writer.execute_batch("ROLLBACK")?;
    private_file(
        &source.join("seats/old-sgt/review.log"),
        b"changed after preview",
    )?;
    assert!(home.import_room(&request).is_err());
    std::os::unix::fs::symlink(fixture.path(), source.join("untrusted"))?;
    assert!(HomeStore::preview_room_import(fixture.path(), "old-room", 32).is_err());
    assert!(!home.db_path().exists());
    assert!(source.join("inbox.sqlite3").is_file());
    Ok(())
}

#[test]
fn publish_failure_keeps_the_backup_invisible_and_retry_adopts_one_archive() -> TestResult {
    let (fixture, source) = closed_fixture()?;
    let home = HomeStore::create(fixture.path())?;
    home.write(|_| Ok(()))?;
    let db = Connection::open(home.db_path())?;
    db.execute_batch(
        "CREATE TRIGGER simulate_import_crash BEFORE INSERT ON group_import
         BEGIN SELECT RAISE(ABORT, 'injected publication failure'); END;",
    )?;
    let preview = HomeStore::preview_room_import(fixture.path(), "old-room", 30)?;
    let files = vec!["seats/old-sgt/review.log".to_owned()];
    let request = ImportRoom {
        room: "old-room",
        fingerprint: &preview.fingerprint,
        evidence: &files,
        at: 31,
    };
    assert!(home.import_room(&request).is_err());
    let view = home.read()?;
    assert!(view.groups().list()?.is_empty());
    assert!(view.import_manifest(&preview.group)?.is_none());
    drop(view);
    assert!(source.join("seats/old-sgt/review.log").is_file());
    assert!(
        fixture
            .path()
            .join("imports")
            .join(&preview.fingerprint)
            .join("inbox.sqlite3")
            .is_file()
    );

    db.execute_batch("DROP TRIGGER simulate_import_crash;")?;
    let manifest = home.import_room(&request)?;
    assert_eq!(home.import_room(&request)?, manifest);
    assert_eq!(home.read()?.groups().list()?.len(), 1);
    Ok(())
}

#[test]
fn import_refuses_unexpired_leases_and_unsafe_sqlite_companions_before_fencing() -> TestResult {
    let (fixture, source) = closed_fixture()?;
    let home = HomeStore::create(fixture.path())?;
    let preview = HomeStore::preview_room_import(fixture.path(), "old-room", 30)?;
    let request = ImportRoom {
        room: "old-room",
        fingerprint: &preview.fingerprint,
        evidence: &[],
        at: 31,
    };
    let store = Store::open(&source)?;
    let (id, _) = store.write_closing(|tx| tx.watch_reader().register("old-sgt", 123, 30, 40))?;
    assert!(HomeStore::preview_room_import(fixture.path(), "old-room", 32).is_err());
    store.write_closing(|tx| tx.watch_reader().leave(id, 31))?;
    let preview = HomeStore::preview_room_import(fixture.path(), "old-room", 32)?;
    let request = ImportRoom {
        fingerprint: &preview.fingerprint,
        ..request
    };
    let companion = source.join("inbox.sqlite3-shm");
    let original = source.join("saved-shm");
    if companion.is_file() {
        fs::rename(&companion, &original)?;
    }
    let sentinel = fixture.path().join("outside");
    private_file(&sentinel, b"outside room")?;
    std::os::unix::fs::symlink(&sentinel, &companion)?;
    assert!(home.import_room(&request).is_err());
    assert_eq!(fs::read(&sentinel)?, b"outside room");
    assert!(fs::symlink_metadata(companion)?.file_type().is_symlink());
    assert!(!home.db_path().exists());
    Ok(())
}
