//! Read and record room closure, and refuse a room that holds a group record.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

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
    conn.execute(
        "INSERT INTO room_close VALUES (1, ?1, ?2)",
        params![at, seat],
    )
    .map_err(error::sql)?;
    Ok(())
}

pub(super) fn refuse_interim_group(conn: &Connection) -> Result<(), Error> {
    let found = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM group_record)", [], |row| {
            row.get(0)
        })
        .map_err(error::sql)?;
    if found {
        return Err(Failure::InterimGroup.into());
    }
    Ok(())
}
