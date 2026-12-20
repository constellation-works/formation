//! Consistent snapshots of closed rooms and atomic publication of their historical metadata.

use cw_base::{Error, Kind};
use cw_fs::Cap;
use cw_sqlite::rusqlite::types::ValueRef;
use cw_sqlite::rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use super::{Snapshot, SnapshotReader, artifact, scaffold};
use crate::contract::import::{ImportFile, ImportManifest, ImportPreview, ImportRoom};
use crate::contract::{ArtifactAccess, ArtifactId, GroupId, GroupLifecycle, StoreFormat, rfc3339};
use crate::driver::sqlite;
use crate::error::{self, Failure};
use crate::{HomeStore, SessionId, Store};

const MAX_DB: u64 = 128 * 1024 * 1024;

const MAX_FILE: u64 = 16 * 1024 * 1024;

const MAX_FILES: usize = 4096;

const MAX_DEPTH: usize = 12;

const MAX_TOTAL: u64 = 256 * 1024 * 1024;

const DB_NAME: &str = "inbox.sqlite3";

struct Source {
    root: PathBuf,
    closed_at: i64,
    closed_by: Option<String>,
    opened_at: i64,
    seats: BTreeSet<String>,
    sessions: Vec<SessionId>,
    preview: ImportPreview,
}

fn refused(message: &'static str) -> Error {
    Error::new(
        Kind::Refused,
        "room_import_refused",
        std::io::Error::other(message),
    )
}

pub(crate) fn preview(home: &Path, room: &str, now: i64) -> Result<ImportPreview, Error> {
    let mut source = inspect(home, room, now)?;
    validate_source_identity(home, &source)?;
    source.preview.imported = existing(home, &source.preview)?.is_some();
    Ok(source.preview)
}

pub(crate) fn run(home: &HomeStore, request: &ImportRoom<'_>) -> Result<ImportManifest, Error> {
    let root = source_root(home.root(), request.room)?;
    let import_dir = home.root().join("imports");
    scaffold::ensure_dir(home.root(), &import_dir)?;
    let _guard = cw_fs::Lock::acquire(
        &import_dir.join("publish.lock"),
        "historical room import",
        Duration::from_secs(5),
    )
    .map_err(Failure::from)?;
    // A closed room refuses normal app writes. This additionally fences a surviving SQLite
    // writer, while keeping the source's schema, records and files on their original paths.
    sqlite::open(&root).preflight().map_err(Failure::from)?;
    let fence = open_db(&root, true)?;
    fence
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| refused("source has an active SQLite writer"))?;
    let source = inspect(home.root(), request.room, request.at)?;
    validate_source_identity(home.root(), &source)?;
    if source.preview.fingerprint != request.fingerprint {
        return Err(refused("source changed; preview the room again"));
    }
    let selected: BTreeSet<&str> = request.evidence.iter().map(String::as_str).collect();
    if selected.len() != request.evidence.len()
        || selected
            .iter()
            .any(|name| !source.preview.files.iter().any(|file| file.path == *name))
    {
        return Err(refused(
            "selected evidence must be unique files recorded in the preview",
        ));
    }
    if let Some(manifest) = existing(home.root(), &source.preview)? {
        if manifest
            .artifacts
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            != selected
        {
            return Err(refused(
                "this source already has a different evidence selection",
            ));
        }
        verify_backup(home.root(), &manifest)?;
        verify_artifacts(home, &manifest)?;
        return Ok(manifest);
    }

    let backup = stage_backup(home.root(), &import_dir, &source, request.at)?;
    let archive = read_bytes(&backup.join(DB_NAME), MAX_DB)?;
    let mut picked = Vec::new();
    let mut artifacts = BTreeMap::new();
    for name in selected {
        let relative = Path::new(name);
        let mut components = relative.components();
        let seat = components
            .next()
            .and_then(|part| part.as_os_str().to_str())
            .filter(|part| *part == "seats")
            .and_then(|_| components.next())
            .and_then(|part| part.as_os_str().to_str())
            .filter(|part| source.seats.contains(*part) && components.next().is_some());
        let record = artifact::prepare_import_file(
            home.root(),
            &source.preview.group,
            request.room,
            name,
            seat,
            &backup.join("private").join(relative),
            request.at,
        )?;
        artifacts.insert(name.to_owned(), record.artifact_id.to_string());
        picked.push(record);
    }
    let manifest = ImportManifest {
        source: source.preview.clone(),
        database_sha256: hash(&archive),
        artifacts,
    };
    // Snapshot and private file copies have already been verified. Recheck the source's file
    // inventory under the SQLite fence, then commit exactly one manifest and closed group.
    if inventory(&source.root)? != source.preview.files {
        return Err(refused("legacy files changed while staging the import"));
    }
    verify_backup(home.root(), &manifest)?;
    publish(home, &source, &manifest, &archive, &picked)?;
    Ok(manifest)
}

fn publish(
    home: &HomeStore,
    source: &Source,
    manifest: &ImportManifest,
    archive: &[u8],
    picked: &[crate::contract::ArtifactRecord],
) -> Result<(), Error> {
    let encoded = serde_json::to_string(manifest).map_err(error::group_encode)?;
    let id = &source.preview.group;
    // The backup contains original IDs, lifecycle, labels and history verbatim. This closed
    // record is an index for artifact permissions and group discovery; it grants no route.
    let attempt = format!("import-{}", source.preview.fingerprint);
    home.write(|tx| {
        for session in &source.sessions {
            if tx.session_route(session)?.is_some() {
                return Err(refused(
                    "a historical session conflicts with a live group route",
                ));
            }
        }
        let alias = GroupId::try_new(source.preview.room.clone())
            .map_err(|_| refused("invalid historical room identity"))?;
        if super::home::group_id_exists(tx.conn, id)?
            || super::home::group_id_exists(tx.conn, &alias)?
        {
            return Err(refused(
                "group identity or historical room name is already reserved",
            ));
        }
        tx.conn
            .execute(
                "INSERT INTO group_record(group_id, id_origin, format_version, revision,
                opening_attempt, lifecycle, opened_at, updated_at, closed_at, closed_by,
                close_kind, close_reason)
             VALUES (?1, 'local', 2, 1, ?2, 'closed', ?3, ?4, ?4, ?5,
                 'incomplete', 'historical import; original closure preserved in archive')",
                params![
                    id.as_str(),
                    attempt,
                    source.opened_at,
                    source.closed_at,
                    source.closed_by
                ],
            )
            .map_err(error::sql)?;
        tx.conn
            .execute(
                "INSERT INTO group_import(group_id, source_room, manifest, snapshot)
             VALUES (?1, ?2, ?3, ?4)",
                params![id.as_str(), source.preview.room, encoded, archive],
            )
            .map_err(error::sql)?;
        for record in picked {
            artifact::insert_imported_file(tx.conn, record)?;
        }
        Ok(())
    })
}

pub(crate) fn manifest(
    connection: &Connection,
    version: u32,
    id: &GroupId,
) -> Result<Option<ImportManifest>, Error> {
    if !sqlite::has_home_import(version) {
        return Ok(None);
    }
    let raw: Option<String> = connection
        .query_row(
            "SELECT manifest FROM group_import WHERE group_id = ?1",
            [id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?;
    raw.map(|encoded| {
        let manifest: ImportManifest = serde_json::from_str(&encoded)
            .map_err(|_| refused("stored import manifest is unreadable"))?;
        if manifest.source.group != *id
            || !crate::contract::bounded_identifier(&manifest.source.room)
            || !crate::contract::is_valid_sha256_hex(&manifest.source.fingerprint)
            || !crate::contract::is_valid_sha256_hex(&manifest.database_sha256)
            || manifest
                .source
                .files
                .iter()
                .any(|file| !safe_relative(&file.path))
            || manifest
                .artifacts
                .keys()
                .any(|key| !manifest.source.files.iter().any(|file| file.path == *key))
        {
            return Err(refused("stored import manifest is invalid"));
        }
        Ok(manifest)
    })
    .transpose()
}

pub(crate) fn manifest_for_room(
    connection: &Connection,
    version: u32,
    room: &str,
) -> Result<Option<ImportManifest>, Error> {
    if !sqlite::has_home_import(version) || !crate::contract::bounded_identifier(room) {
        return Ok(None);
    }
    let raw: Option<String> = connection
        .query_row(
            "SELECT group_id FROM group_import WHERE source_room = ?1",
            [room],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?;
    raw.map(|id| {
        let id = GroupId::try_new(id).map_err(|_| refused("invalid historical alias"))?;
        let manifest = manifest(connection, version, &id)?
            .ok_or_else(|| refused("historical alias lacks its manifest"))?;
        if manifest.source.room != room {
            return Err(refused("historical alias differs from its manifest"));
        }
        Ok(manifest)
    })
    .transpose()
}

pub(crate) fn manifests(view: &super::HomeSnapshot) -> Result<Vec<ImportManifest>, Error> {
    let mut entries = Vec::new();
    for group in view.groups().list()? {
        if let Some(manifest) = view.import_manifest(&group.id)? {
            entries.push(manifest);
        }
    }
    Ok(entries)
}

pub(crate) fn copy_recovery(
    source: &Path,
    destination: &Path,
    manifest: &ImportManifest,
) -> Result<(), Error> {
    verify_backup(source, manifest)?;
    let from = backup_root(source, &manifest.source.fingerprint)?;
    let to = backup_root(destination, &manifest.source.fingerprint)?;
    let private = to.join("private");
    scaffold::ensure_dir(destination, &private)?;
    for file in &manifest.source.files {
        let path = private.join(&file.path);
        if let Some(parent) = path.parent() {
            scaffold::ensure_dir(&private, parent)?;
        }
        let bytes = read_bytes(&from.join("private").join(&file.path), MAX_FILE)?;
        if hash(&bytes) != file.sha256 {
            return Err(refused(
                "private archive evidence changed during recovery copy",
            ));
        }
        cw_fs::create_new(&path, &bytes).map_err(Failure::from)?;
    }
    let archive = read_bytes(&from.join(DB_NAME), MAX_DB)?;
    if hash(&archive) != manifest.database_sha256 {
        return Err(refused("archived database changed during recovery copy"));
    }
    cw_fs::create_new(&to.join(DB_NAME), &archive).map_err(Failure::from)?;
    verify_backup(destination, manifest)
}

pub(crate) fn snapshot(home: &Path, manifest: &ImportManifest) -> Result<Snapshot, Error> {
    let root = backup_root(home, &manifest.source.fingerprint)?;
    if !cw_fs::inspect_dir(&home.join("imports")).map_err(Failure::from)?
        || !cw_fs::inspect_dir(&root).map_err(Failure::from)?
    {
        return Err(refused("historical backup directory is unavailable"));
    }
    let path = root.join(DB_NAME);
    if hash(&read_bytes(&path, MAX_DB)?) != manifest.database_sha256 {
        return Err(refused(
            "historical backup database failed integrity verification",
        ));
    }
    let conn = immutable_db(&path)?;
    let version = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(error::sql)?;
    if version != manifest.source.schema_version
        || hash(&read_bytes(&path, MAX_DB)?) != manifest.database_sha256
    {
        return Err(refused("historical backup changed during verified open"));
    }
    Ok(Snapshot {
        reader: SnapshotReader::Archive {
            conn: Box::new(conn),
            version,
        },
    })
}

fn immutable_db(path: &Path) -> Result<Connection, Error> {
    let real = scaffold::canonical(path)?;
    let path = real
        .to_str()
        .ok_or_else(|| refused("archive path must be valid UTF-8"))?;
    let mut uri = String::from("file:");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/._-".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri.push_str("?mode=ro&immutable=1");
    let connection = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(error::sql)?;
    connection
        .execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN;")
        .map_err(error::sql)?;
    Ok(connection)
}

pub(crate) fn restore(home: &HomeStore, id: &GroupId, destination: &Path) -> Result<(), Error> {
    let view = home.read_compat()?;
    let manifest = view
        .import_manifest(id)?
        .ok_or_else(|| refused("there is no imported archive for this group"))?;
    verify_backup(home.root(), &manifest)?;
    let archive = archived_bytes(&view.reader, id)?;
    if hash(&archive) != manifest.database_sha256 {
        return Err(refused(
            "shared archive database failed integrity verification",
        ));
    }
    if !cw_fs::inspect_dir(destination).map_err(Failure::from)? {
        cw_fs::create_private_dir(destination).map_err(Failure::from)?;
    }
    if !cw_fs::list(destination).map_err(Failure::from)?.is_empty() {
        return Err(refused(
            "restore destination must be a private empty directory",
        ));
    }
    let destination = scaffold::canonical(destination)?;
    let stage = cw_fs::stage_copy(&destination).map_err(Failure::from)?;
    cw_fs::write_atomic(&stage.path().join(DB_NAME), &archive).map_err(Failure::from)?;
    let backup = backup_root(home.root(), &manifest.source.fingerprint)?.join("private");
    for file in manifest.source.files {
        let bytes = read_bytes(&backup.join(&file.path), MAX_FILE)?;
        if hash(&bytes) != file.sha256 {
            return Err(refused("historical backup file changed during restore"));
        }
        let path = stage.path().join(file.path);
        if let Some(parent) = path.parent() {
            scaffold::ensure_dir(stage.path(), parent)?;
        }
        cw_fs::write_atomic(&path, &bytes).map_err(Failure::from)?;
    }
    stage
        .publish()
        .map_err(|_| refused("restore publication needs reconciliation"))?;
    Ok(())
}

fn archived_bytes(db: &Connection, id: &GroupId) -> Result<Vec<u8>, Error> {
    db.query_row(
        "SELECT snapshot FROM group_import WHERE group_id = ?1",
        [id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

pub(crate) fn verify_backup(home: &Path, manifest: &ImportManifest) -> Result<(), Error> {
    let _ = snapshot(home, manifest)?;
    let root = backup_root(home, &manifest.source.fingerprint)?.join("private");
    if inventory(&root)? != manifest.source.files {
        return Err(refused(
            "historical backup files failed integrity verification",
        ));
    }
    Ok(())
}

fn verify_artifacts(home: &HomeStore, manifest: &ImportManifest) -> Result<(), Error> {
    for raw in manifest.artifacts.values() {
        let id = ArtifactId::try_new(raw)
            .map_err(|_| refused("stored import artifact identity is invalid"))?;
        home.verify_artifact(&manifest.source.group, &id, ArtifactAccess::Operator)?;
    }
    Ok(())
}

fn safe_relative(text: &str) -> bool {
    !text.is_empty()
        && !text.contains(['\\', ':'])
        && Path::new(text)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn existing(home: &Path, source: &ImportPreview) -> Result<Option<ImportManifest>, Error> {
    match HomeStore::open(home) {
        Ok(store) => {
            let snapshot = store.read_compat()?;
            let result = snapshot.import_manifest(&source.group)?;
            if let Some(manifest) = &result {
                if manifest.source.room != source.room
                    || manifest.source.fingerprint != source.fingerprint
                {
                    return Err(refused(
                        "imported identity belongs to different source contents",
                    ));
                }
            } else if snapshot.groups().get(&source.group)?.is_some() {
                return Err(refused("an existing group owns this identity"));
            }
            Ok(result)
        }
        Err(error) if error.kind() == Kind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn validate_source_identity(home: &Path, source: &Source) -> Result<(), Error> {
    let rooms = home.join("rooms");
    for name in cw_fs::list(&rooms).map_err(Failure::from)? {
        if name == source.preview.room {
            continue;
        }
        let candidate = rooms.join(&name);
        if !matches!(scaffold::peek(&candidate)?, scaffold::Entry::Dir) {
            continue;
        }
        let store = match Store::open(&candidate) {
            Ok(store) => store,
            Err(error) if error.kind() == Kind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let format = store.read_compat()?.group().store_format()?;
        if name == source.preview.group.as_str()
            || matches!(format, StoreFormat::VersionedGroup(record)
                if record.id == source.preview.group || record.id.as_str() == source.preview.room)
        {
            return Err(refused(
                "another legacy source uses the same room or group identity",
            ));
        }
    }
    let store = match HomeStore::open(home) {
        Ok(store) => store,
        Err(error) if error.kind() == Kind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let snapshot = store.read_compat()?;
    if source.preview.group.as_str() != source.preview.room {
        let alias = GroupId::try_new(source.preview.room.clone())
            .map_err(|_| refused("invalid historical room identity"))?;
        if snapshot.groups().get(&alias)?.is_some() {
            return Err(refused(
                "the source room name conflicts with a live home identity",
            ));
        }
    }
    for session in &source.sessions {
        if snapshot.session_route(session)?.is_some() {
            return Err(refused(
                "a historical session conflicts with a live group route",
            ));
        }
    }
    Ok(())
}

fn stage_backup(home: &Path, parent: &Path, source: &Source, now: i64) -> Result<PathBuf, Error> {
    let backup = backup_root(home, &source.preview.fingerprint)?;
    scaffold::ensure_dir(parent, &backup)?;
    let backup = scaffold::canonical(&backup)?;
    if cw_fs::inspect_file(&backup.join(DB_NAME)).map_err(Failure::from)? {
        let imported = database_fingerprint(&immutable_db(&backup.join(DB_NAME))?, now)?;
        if imported != database_fingerprint(&Store::open(&source.root)?.read_compat()?.reader, now)?
            || inventory(&backup.join("private"))? != source.preview.files
        {
            return Err(refused("staged backup does not match the frozen preview"));
        }
        return Ok(backup);
    }
    let stage = cw_fs::stage_copy(&backup).map_err(Failure::from)?;
    let target = stage.path().join(DB_NAME);
    open_db(&source.root, false)?
        .execute("VACUUM INTO ?1", [target.to_string_lossy().as_ref()])
        .map_err(error::sql)?;
    scaffold::chmod(&target, 0o600)?;
    let copied = database_fingerprint(&immutable_db(&target)?, now)?;
    if copied != database_fingerprint(&Store::open(&source.root)?.read_compat()?.reader, now)? {
        return Err(refused("backup differs from the committed source snapshot"));
    }
    let private = stage.path().join("private");
    scaffold::ensure_dir(stage.path(), &private)?;
    for file in &source.preview.files {
        let relative = Path::new(&file.path);
        let bytes = read_bytes(&source.root.join(relative), MAX_FILE)?;
        if bytes.len() as u64 != file.size || hash(&bytes) != file.sha256 {
            return Err(refused("legacy file changed while staging the import"));
        }
        let destination = private.join(relative);
        if let Some(parent) = destination.parent() {
            scaffold::ensure_dir(&private, parent)?;
        }
        cw_fs::write_atomic(&destination, &bytes).map_err(Failure::from)?;
    }
    if inventory(&private)? != source.preview.files {
        return Err(refused("written backup files do not match the preview"));
    }
    stage
        .publish()
        .map_err(|_| refused("backup publication needs reconciliation"))?;
    Ok(backup)
}

fn backup_root(home: &Path, fingerprint: &str) -> Result<PathBuf, Error> {
    if !crate::contract::is_valid_sha256_hex(fingerprint) {
        return Err(refused("invalid historical backup identity"));
    }
    Ok(home.join("imports").join(fingerprint))
}

fn source_root(home: &Path, room: &str) -> Result<PathBuf, Error> {
    if !crate::contract::bounded_identifier(room) {
        return Err(refused("name one room under rooms/ without using a path"));
    }
    let rooms = home.join("rooms");
    if !cw_fs::inspect_dir(&rooms).map_err(Failure::from)? {
        return Err(refused("no source rooms directory"));
    }
    let directory = rooms.join(room);
    Store::open(&directory)?;
    scaffold::canonical(&directory)
}

fn inspect(home: &Path, room: &str, now: i64) -> Result<Source, Error> {
    let root = source_root(home, room)?;
    let stored = Store::open(&root)?.read_compat()?;
    let schema_version = stored.reader.version();
    let (group, opened_at, closed_at, closed_by) = match stored.group().store_format()? {
        StoreFormat::LegacyRoom {
            closed: Some((at, by)),
            ..
        } => (
            GroupId::try_new(room).map_err(|_| refused("invalid historical group identity"))?,
            stored
                .roster()
                .application()?
                .map_or(at, |(opened, _)| opened),
            at,
            Some(by),
        ),
        StoreFormat::VersionedGroup(record) => {
            let GroupLifecycle::Closed(closure) = record.lifecycle else {
                return Err(refused(
                    "only closed rooms or singleton groups can be imported",
                ));
            };
            (record.id, record.opened_at, closure.at, closure.by)
        }
        StoreFormat::LegacyRoom { closed: None, .. } => {
            return Err(refused(
                "only closed rooms or singleton groups can be imported",
            ));
        }
    };
    let seats = stored
        .seats()
        .presence()?
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let sessions = {
        let mut query = stored
            .reader
            .prepare("SELECT session_id FROM seats WHERE session_id IS NOT NULL ORDER BY name")
            .map_err(error::sql)?;
        let rows = query
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(error::sql)?;
        rows.map(|row| {
            SessionId::try_new(row.map_err(error::sql)?)
                .map_err(|_| refused("source has an invalid historical session ID"))
        })
        .collect::<Result<Vec<_>, Error>>()?
    };
    let (db, counts) = database_fingerprint(&stored.reader, now)?;
    if rfc3339(closed_at).is_none() {
        return Err(refused("source has an invalid historical close date"));
    }
    let files = inventory(&root)?;
    let state = serde_json::to_vec(&(room, &group, db, &files)).map_err(error::group_encode)?;
    Ok(Source {
        root,
        closed_at,
        closed_by,
        opened_at,
        seats,
        sessions,
        preview: ImportPreview {
            room: room.to_owned(),
            group,
            schema_version,
            fingerprint: hash(&state),
            counts,
            files,
            imported: false,
        },
    })
}

fn open_db(root: &Path, write_lock: bool) -> Result<Connection, Error> {
    let path = root.join(DB_NAME);
    if !cw_fs::inspect_file(&path).map_err(Failure::from)? {
        return Err(refused("closed source database is missing"));
    }
    let flags = if write_lock {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let connection = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)
        .map_err(error::sql)?;
    connection
        .busy_timeout(Duration::ZERO)
        .map_err(error::sql)?;
    Ok(connection)
}

fn database_fingerprint(
    db: &Connection,
    now: i64,
) -> Result<(String, BTreeMap<String, u64>), Error> {
    let integrity: String = db
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(error::sql)?;
    if integrity != "ok"
        || db
            .prepare("PRAGMA foreign_key_check")
            .map_err(error::sql)?
            .exists([])
            .map_err(error::sql)?
    {
        return Err(refused(
            "source database failed its integrity or reference checks",
        ));
    }
    let version: u32 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(error::sql)?;
    let mut digest = Sha256::new();
    digest.update(version.to_be_bytes());
    let mut counts = BTreeMap::new();
    let mut list = db
        .prepare(
            "SELECT name, sql FROM sqlite_schema
        WHERE type = 'table' ORDER BY name",
        )
        .map_err(error::sql)?;
    let tables = list
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(error::sql)?;
    for table in tables {
        let (name, schema) = table.map_err(error::sql)?;
        if !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            || schema
                .to_ascii_uppercase()
                .starts_with("CREATE VIRTUAL TABLE")
        {
            return Err(refused("source contains an unsupported table declaration"));
        }
        check_leases(db, &name, now)?;
        add(&mut digest, name.as_bytes());
        add(&mut digest, schema.as_bytes());
        counts.insert(name.clone(), hash_table(db, &name, &mut digest)?);
    }
    Ok((hex(&digest.finalize()), counts))
}

fn check_leases(db: &Connection, table: &str, now: i64) -> Result<(), Error> {
    let statement = match table {
        "watch_participant" => "SELECT 1 FROM watch_participant WHERE expires_at > ?1 LIMIT 1",
        "hook_waiter" => "SELECT 1 FROM hook_waiter WHERE expires_at > ?1 LIMIT 1",
        _ => return Ok(()),
    };
    if db
        .prepare(statement)
        .map_err(error::sql)?
        .exists([now])
        .map_err(error::sql)?
    {
        return Err(refused(
            "source still has active reader or hook waiter leases",
        ));
    }
    Ok(())
}

fn hash_table(db: &Connection, name: &str, digest: &mut Sha256) -> Result<u64, Error> {
    let width = db
        .prepare(&format!("SELECT * FROM \"{name}\""))
        .map_err(error::sql)?
        .column_count();
    let order = (1..=width)
        .map(|index| format!("{index} COLLATE BINARY"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut query = db
        .prepare(&format!("SELECT * FROM \"{name}\" ORDER BY {order}"))
        .map_err(error::sql)?;
    let mut rows = query.query([]).map_err(error::sql)?;
    let mut count = 0u64;
    while let Some(row) = rows.next().map_err(error::sql)? {
        count += 1;
        for column in 0..width {
            match row.get_ref(column).map_err(error::sql)? {
                ValueRef::Null => digest.update([0]),
                ValueRef::Integer(value) => {
                    digest.update([1]);
                    digest.update(value.to_be_bytes());
                }
                ValueRef::Real(value) => {
                    digest.update([2]);
                    digest.update(value.to_bits().to_be_bytes());
                }
                ValueRef::Text(value) => {
                    digest.update([3]);
                    add(digest, value);
                }
                ValueRef::Blob(value) => {
                    digest.update([4]);
                    add(digest, value);
                }
            }
        }
    }
    Ok(count)
}

fn add(digest: &mut Sha256, value: &[u8]) {
    digest.update((value.len() as u64).to_be_bytes());
    digest.update(value);
}

fn hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read_bytes(path: &Path, max: u64) -> Result<Vec<u8>, Error> {
    cw_fs::read(path, Cap::bytes(max)).map_err(|error| Failure::from(error).into())
}

fn inventory(root: &Path) -> Result<Vec<ImportFile>, Error> {
    if !cw_fs::inspect_dir(root).map_err(Failure::from)? {
        return Err(refused("private source directory is missing"));
    }
    let mut files = Vec::new();
    walk(root, root, 0, &mut files, &mut 0)?;
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(files)
}

fn walk(
    root: &Path,
    directory: &Path,
    depth: usize,
    files: &mut Vec<ImportFile>,
    total: &mut u64,
) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(refused("legacy file inventory exceeds maximum depth"));
    }
    for name in cw_fs::list(directory).map_err(Failure::from)? {
        if depth == 0
            && matches!(
                name.as_str(),
                DB_NAME | "inbox.sqlite3-wal" | "inbox.sqlite3-shm"
            )
        {
            continue;
        }
        let path = directory.join(name);
        match scaffold::peek(&path)? {
            scaffold::Entry::Dir => {
                if !cw_fs::inspect_dir(&path).map_err(Failure::from)? {
                    return Err(refused("legacy directory changed during inventory"));
                }
                walk(root, &path, depth + 1, files, total)?;
            }
            scaffold::Entry::File { .. } => {
                let content = read_bytes(&path, MAX_FILE)?;
                let relative = path
                    .strip_prefix(root)
                    .ok()
                    .and_then(Path::to_str)
                    .ok_or_else(|| refused("legacy file does not have a safe relative path"))?;
                if !safe_relative(relative) {
                    return Err(refused("legacy file has an unsafe relative path"));
                }
                let size = content.len() as u64;
                *total += size;
                if files.len() >= MAX_FILES || *total > MAX_TOTAL {
                    return Err(refused("legacy file inventory exceeds maximum size"));
                }
                files.push(ImportFile {
                    path: relative.to_owned(),
                    size,
                    sha256: hash(&content),
                });
            }
            scaffold::Entry::Missing | scaffold::Entry::Link | scaffold::Entry::Other => {
                return Err(refused(
                    "legacy file inventory includes a link or special file",
                ));
            }
        }
    }
    Ok(())
}
