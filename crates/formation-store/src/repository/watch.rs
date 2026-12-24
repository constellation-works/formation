//! Read the watch set visible in a legacy room snapshot.

use cw_base::Error;
use cw_sqlite::rusqlite::types::Type;
use cw_sqlite::rusqlite::{Connection, Row};

use crate::contract::{WatchEntry, WatchLeaseStatus, WatchState};
use crate::error;

/// The watch set visible in a committed read.
pub struct WatchRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) has_set: bool,
    pub(crate) has_reader: bool,
}

impl WatchRead<'_> {
    /// Reader state and standbys as of `now`, without upgrading older rooms.
    pub fn readers(&self, now: i64) -> Result<WatchLeaseStatus, Error> {
        if self.has_reader {
            super::watch_reader::readers(self.conn, now)
        } else {
            Ok(WatchLeaseStatus::default())
        }
    }

    /// Whether the invocation still owns a live reader lease.
    pub fn holds_lease(&self, id: i64, now: i64) -> Result<bool, Error> {
        if self.has_reader {
            super::watch_reader::holds_lease(self.conn, id, now)
        } else {
            Ok(false)
        }
    }

    /// Every watch, ordered by name and then recipient.
    ///
    /// A room that predates the watch set has none.
    pub fn list(&self) -> Result<Vec<WatchEntry>, Error> {
        if self.has_set {
            list(self.conn, self.has_reader)
        } else {
            Ok(Vec::new())
        }
    }
}

fn list(conn: &Connection, has_reader: bool) -> Result<Vec<WatchEntry>, Error> {
    let revision = if has_reader { "revision" } else { "0" };
    let mut statement = conn
        .prepare(&format!(
            "SELECT recipient, name, command, cwd, every, state, added_by, added_at,
                    last_read, last_result,
                    (SELECT count(*) FROM watch_handover
                      WHERE seat = watch_set.recipient AND probe = watch_set.name), {revision}
               FROM watch_set ORDER BY name, recipient"
        ))
        .map_err(error::sql)?;
    statement
        .query_map([], entry)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}

pub(super) fn entry(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<WatchEntry> {
    let token: String = row.get(5)?;
    let state = WatchState::parse(&token).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            5,
            Type::Text,
            format!("unknown watch state `{token}`").into(),
        )
    })?;
    Ok(WatchEntry {
        recipient: row.get(0)?,
        name: row.get(1)?,
        command: row.get(2)?,
        cwd: row.get(3)?,
        every: row.get(4)?,
        state,
        added_by: row.get(6)?,
        added_at: row.get(7)?,
        last_read: row.get(8)?,
        last_result: row.get(9)?,
        remembered: row.get(10)?,
        revision: row.get(11)?,
    })
}
