//! Read and record room closure, and fence legacy room writes against versioned groups.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::GROUP_FORMAT_VERSION;
use crate::driver::sqlite;
use crate::error;
use crate::error::Failure;

pub(super) fn closure(conn: &Connection) -> Result<Option<(i64, String)>, Error> {
    conn.query_row(
        "SELECT closed_at, closed_by FROM room_close WHERE singleton = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(error::sql)
}

pub(super) fn close(conn: &Connection, at: i64, seat: &str) -> Result<(), Error> {
    fence_legacy_write(conn)?;
    conn.execute(
        "INSERT INTO room_close VALUES (1, ?1, ?2)",
        params![at, seat],
    )
    .map_err(error::sql)?;
    Ok(())
}

/// Refuse legacy room writes when this store holds a versioned group or an unsupported format.
pub(crate) fn fence_legacy_write(conn: &Connection) -> Result<(), Error> {
    let existing: Option<(String, i64)> = conn
        .query_row(
            "SELECT group_id, format_version FROM group_record WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error::sql)?;
    let Some((group_id, raw_format)) = existing else {
        return Ok(());
    };
    let format_version = u32::try_from(raw_format).map_err(|_| {
        Failure::GroupCorrupt(format!("group format version out of range: {raw_format}"))
    })?;
    if format_version != GROUP_FORMAT_VERSION {
        return Err(Failure::UnsupportedGroupFormat {
            found: format_version,
            supported: GROUP_FORMAT_VERSION,
        }
        .into());
    }
    Err(Failure::LegacyWriteFenced(group_id).into())
}

/// Whether a migrated database already contains legacy room state.
pub(crate) fn has_legacy_state(conn: &Connection) -> Result<bool, Error> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM seats WHERE name != 'admiral')
             OR EXISTS(SELECT 1 FROM messages)
             OR EXISTS(SELECT 1 FROM roster_seat)
             OR EXISTS(SELECT 1 FROM roster_application)
             OR EXISTS(SELECT 1 FROM room_close)
             OR EXISTS(SELECT 1 FROM room_grant)
             OR EXISTS(SELECT 1 FROM room_request)
             OR EXISTS(SELECT 1 FROM room_rule)
             OR EXISTS(SELECT 1 FROM watch_set)
             OR EXISTS(SELECT 1 FROM seat_card)
             OR EXISTS(SELECT 1 FROM room_house_catalog)
             OR EXISTS(SELECT 1 FROM room_house_subject)
             OR EXISTS(SELECT 1 FROM watch_participant)
             OR EXISTS(SELECT 1 FROM audit)",
        [],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

/// Whether a read-only snapshot at `schema_version` already contains legacy room state.
pub(crate) fn has_legacy_state_at(conn: &Connection, schema_version: u32) -> Result<bool, Error> {
    if exists(
        conn,
        "SELECT EXISTS(SELECT 1 FROM seats WHERE name != 'admiral')",
    )? || exists(conn, "SELECT EXISTS(SELECT 1 FROM messages)")?
    {
        return Ok(true);
    }
    let checks = [
        (schema_version >= 3, "SELECT EXISTS(SELECT 1 FROM audit)"),
        (
            sqlite::has_watch_set(schema_version),
            "SELECT EXISTS(SELECT 1 FROM watch_set)",
        ),
        (
            sqlite::has_watch_reader(schema_version),
            "SELECT EXISTS(SELECT 1 FROM watch_participant)",
        ),
        (
            schema_version >= 14,
            "SELECT EXISTS(SELECT 1 FROM roster_seat)",
        ),
        (
            sqlite::has_grant(schema_version),
            "SELECT EXISTS(SELECT 1 FROM room_grant)",
        ),
        (
            sqlite::has_grant_house(schema_version),
            "SELECT EXISTS(SELECT 1 FROM room_house_catalog)",
        ),
        (
            sqlite::has_request(schema_version),
            "SELECT EXISTS(SELECT 1 FROM room_request)",
        ),
        (
            schema_version >= 18,
            "SELECT EXISTS(SELECT 1 FROM roster_application)",
        ),
        (
            sqlite::has_room_close(schema_version),
            "SELECT EXISTS(SELECT 1 FROM room_close)",
        ),
        (
            sqlite::has_rule(schema_version),
            "SELECT EXISTS(SELECT 1 FROM room_rule)",
        ),
        (
            sqlite::has_rule(schema_version),
            "SELECT EXISTS(SELECT 1 FROM room_house_subject)",
        ),
        (
            sqlite::has_card(schema_version),
            "SELECT EXISTS(SELECT 1 FROM seat_card)",
        ),
    ];
    for (present, query) in checks {
        if present && exists(conn, query)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn exists(conn: &Connection, query: &str) -> Result<bool, Error> {
    conn.query_row(query, [], |row| row.get(0))
        .map_err(error::sql)
}
