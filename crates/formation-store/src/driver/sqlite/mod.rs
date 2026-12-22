//! Open the Formation database with a bounded write wait and WAL checkpoint helpers.

mod schema;

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, ErrorCode, OpenFlags};
use std::path::Path;
use std::time::Duration;

use crate::contract::{HOME_DB_FILENAME, WalCheckpointFrames};
use crate::error::Failure;

/// SQLite `PRAGMA synchronous` numeric value for `FULL`.
const SYNCHRONOUS_FULL: i64 = 2;

pub(crate) fn open(root: &Path) -> cw_sqlite::Db {
    cw_sqlite::Db::new(root.join("inbox.sqlite3"), schema::MIGRATIONS)
        .lock_wait(Duration::from_secs(5))
}

pub(crate) fn open_home(root: &Path, lock_wait: Duration) -> cw_sqlite::Db {
    cw_sqlite::Db::new(root.join(HOME_DB_FILENAME), schema::HOME_MIGRATIONS).lock_wait(lock_wait)
}

/// Open the database at `path` as one that never changes, inside a read transaction.
///
/// SQLite then opens the main file alone, read-only and without a lock: it creates no `-wal` or
/// `-shm` and ignores one that exists. Use it only where no process writes the database.
pub(crate) fn open_immutable(path: &Path) -> Result<Connection, Error> {
    let real = crate::repository::scaffold::canonical(path)?;
    let path = real.to_str().ok_or(Failure::DatabasePath)?;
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
    .map_err(crate::error::sql)?;
    connection
        .execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN;")
        .map_err(crate::error::sql)?;
    Ok(connection)
}

/// Confirm that `conn` still runs with `PRAGMA synchronous = FULL` (`2`).
pub(crate) fn is_synchronous_full(conn: &Connection, path: &Path) -> Result<bool, Error> {
    let level: i64 = conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .map_err(|source| {
            Failure::from(cw_sqlite::Error::sqlite(
                "read synchronous mode of",
                path,
                source,
            ))
        })?;
    Ok(level == SYNCHRONOUS_FULL)
}

/// Run one non-blocking `PRAGMA wal_checkpoint(PASSIVE)` outside any transaction on a
/// `cw_sqlite::Writer` connection.
///
/// `cw-sqlite 0.1.0` exposes `Writer::checkpoint_truncate` and `Writer::connection()`, but has no
/// `checkpoint_passive` or frame-count reporting wrapper; this helper bridges that library gap
/// through the supported `Writer::connection()` handle without altering `synchronous=FULL` or
/// sidecar persistence.
pub(crate) fn checkpoint_passive(
    conn: &Connection,
    path: &Path,
) -> Result<WalCheckpointFrames, Error> {
    if !conn.is_autocommit() {
        return Err(Failure::from(cw_sqlite::Error::sqlite(
            "checkpoint the write-ahead log of",
            path,
            cw_sqlite::rusqlite::Error::SqliteFailure(
                cw_sqlite::rusqlite::ffi::Error::new(cw_sqlite::rusqlite::ffi::SQLITE_MISUSE),
                Some(String::from(
                    "cannot checkpoint the write-ahead log inside an open transaction",
                )),
            ),
        ))
        .into());
    }
    let result: cw_sqlite::rusqlite::Result<(i64, i64, i64)> = conn
        .prepare_cached("PRAGMA wal_checkpoint(PASSIVE)")
        .and_then(|mut statement| {
            statement.query_row([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        });
    match result {
        Ok((0, -1, -1)) => {
            verify_wal_mode(conn, path)?;
            Ok(WalCheckpointFrames {
                busy: false,
                current_frames: None,
                checkpointed_frames: None,
            })
        }
        Ok((busy_raw, log_raw, checkpointed_raw)) => Ok(WalCheckpointFrames {
            busy: busy_raw != 0,
            current_frames: u64::try_from(log_raw).ok(),
            checkpointed_frames: u64::try_from(checkpointed_raw).ok(),
        }),
        Err(source)
            if matches!(
                source.sqlite_error_code(),
                Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
            ) =>
        {
            Ok(WalCheckpointFrames {
                busy: true,
                current_frames: None,
                checkpointed_frames: None,
            })
        }
        Err(source) => Err(Failure::from(cw_sqlite::Error::sqlite(
            "checkpoint the write-ahead log of",
            path,
            source,
        ))
        .into()),
    }
}

/// Run a bounded `TRUNCATE` checkpoint through `cw_sqlite::Writer::checkpoint_truncate()`.
///
/// On contention (`cw_sqlite::Error::Locked`), defers safely by probing non-blocking WAL frame
/// counts through [`checkpoint_passive`] while preserving `busy = true`.
pub(crate) fn checkpoint_truncate(
    writer: &cw_sqlite::Writer,
    path: &Path,
) -> Result<WalCheckpointFrames, Error> {
    match writer.checkpoint_truncate() {
        Ok(()) => Ok(WalCheckpointFrames {
            busy: false,
            current_frames: Some(0),
            checkpointed_frames: Some(0),
        }),
        Err(cw_sqlite::Error::Locked { .. }) => {
            let probed = checkpoint_passive(writer.connection(), path).unwrap_or_default();
            Ok(WalCheckpointFrames {
                busy: true,
                current_frames: probed.current_frames,
                checkpointed_frames: probed.checkpointed_frames,
            })
        }
        Err(error) => Err(Failure::from(error).into()),
    }
}

fn verify_wal_mode(conn: &Connection, path: &Path) -> Result<(), Error> {
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .map_err(|source| {
            Failure::from(cw_sqlite::Error::sqlite(
                "read journal mode of",
                path,
                source,
            ))
        })?;
    if mode.eq_ignore_ascii_case("wal") {
        return Ok(());
    }
    Err(Failure::from(cw_sqlite::Error::NotWal {
        path: path.to_path_buf(),
        mode,
    })
    .into())
}

pub(crate) fn has_session_column(version: u32) -> bool {
    version >= schema::SESSION_SCHEMA_VERSION
}

pub(crate) fn has_sent_column(version: u32) -> bool {
    version >= schema::SENT_SCHEMA_VERSION
}

pub(crate) fn has_delivered_column(version: u32) -> bool {
    version >= schema::DELIVERED_SCHEMA_VERSION
}

pub(crate) fn has_watch_set(version: u32) -> bool {
    version >= schema::WATCH_SET_SCHEMA_VERSION
}

pub(crate) fn has_watch_reader(version: u32) -> bool {
    version >= schema::WATCH_READER_SCHEMA_VERSION
}

pub(crate) fn has_hook_state(version: u32) -> bool {
    version >= schema::HOOK_STATE_SCHEMA_VERSION
}

pub(crate) fn has_watch_mail(version: u32) -> bool {
    version >= schema::WATCH_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_hook_waiter(version: u32) -> bool {
    version >= schema::HOOK_WAITER_SCHEMA_VERSION
}

pub(crate) fn has_grant(version: u32) -> bool {
    version >= schema::GRANT_SCHEMA_VERSION
}

pub(crate) fn has_grant_house(version: u32) -> bool {
    version >= schema::GRANT_HOUSE_SCHEMA_VERSION
}

pub(crate) fn has_request(version: u32) -> bool {
    version >= schema::REQUEST_SCHEMA_VERSION
}

pub(crate) fn has_request_history(version: u32) -> bool {
    version >= schema::REQUEST_HISTORY_SCHEMA_VERSION
}

pub(crate) fn has_room_close(version: u32) -> bool {
    version >= schema::ROOM_CLOSE_SCHEMA_VERSION
}

pub(crate) fn has_terminal_mail(version: u32) -> bool {
    version >= schema::TERMINAL_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_request_mail(version: u32) -> bool {
    version >= schema::REQUEST_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_reply_mail(version: u32) -> bool {
    version >= schema::REPLY_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_rule(version: u32) -> bool {
    version >= schema::RULE_SCHEMA_VERSION
}

pub(crate) fn has_card(version: u32) -> bool {
    version >= schema::CARD_SCHEMA_VERSION
}

pub(crate) fn has_request_binds(version: u32) -> bool {
    version >= schema::REQUEST_BINDS_SCHEMA_VERSION
}

pub(crate) fn has_roster_seat_workspace(version: u32) -> bool {
    version >= schema::ROSTER_SEAT_WORKSPACE_SCHEMA_VERSION
}

pub(crate) fn has_group(version: u32) -> bool {
    version >= schema::GROUP_SCHEMA_VERSION
}

pub(crate) fn has_home_store(version: u32) -> bool {
    version >= schema::HOME_SCHEMA_VERSION
}

pub(crate) fn has_home_coordination(version: u32) -> bool {
    version >= schema::HOME_COORDINATION_SCHEMA_VERSION
}

pub(crate) fn has_home_session_routing(version: u32) -> bool {
    version >= schema::HOME_SESSION_ROUTING_SCHEMA_VERSION
}

pub(crate) fn has_home_artifact(version: u32) -> bool {
    version >= schema::HOME_ARTIFACT_SCHEMA_VERSION
}

pub(crate) fn has_home_staffing(version: u32) -> bool {
    version >= schema::HOME_STAFFING_SCHEMA_VERSION
}

pub(crate) fn has_home_roster_unit(version: u32) -> bool {
    version >= schema::HOME_ROSTER_UNIT_SCHEMA_VERSION
}

pub(crate) fn has_home_pickup(version: u32) -> bool {
    version >= schema::HOME_PICKUP_SCHEMA_VERSION
}

pub(crate) fn has_home_unit(version: u32) -> bool {
    version >= schema::HOME_UNIT_SCHEMA_VERSION
}

pub(crate) fn has_home_pickup_replace(version: u32) -> bool {
    version >= schema::HOME_PICKUP_REPLACE_SCHEMA_VERSION
}

pub(crate) fn has_home_duty(version: u32) -> bool {
    version >= schema::HOME_DUTY_SCHEMA_VERSION
}

pub(crate) fn has_home_mode(version: u32) -> bool {
    version >= schema::HOME_MODE_SCHEMA_VERSION
}

pub(crate) fn has_home_import(version: u32) -> bool {
    version >= schema::HOME_IMPORT_SCHEMA_VERSION
}

pub(crate) fn has_home_handoff(version: u32) -> bool {
    version >= schema::HOME_HANDOFF_SCHEMA_VERSION
}

pub(crate) fn has_home_predecessor(version: u32) -> bool {
    version >= schema::HOME_PREDECESSOR_SCHEMA_VERSION
}

pub(crate) fn has_home_pickup_intent(version: u32) -> bool {
    version >= schema::HOME_PICKUP_INTENT_SCHEMA_VERSION
}
