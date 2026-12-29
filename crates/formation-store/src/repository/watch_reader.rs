//! Read watch reader registrations and lease state from a legacy room.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, Row, params};

use crate::contract::{WatchLeaseStatus, WatchParticipant};
use crate::error;

pub(super) fn holds_lease(conn: &Connection, id: i64, now: i64) -> Result<bool, Error> {
    conn.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM watch_reader AS r JOIN watch_participant AS p ON r.reader_id = p.id
             WHERE p.id = ?1 AND p.expires_at > ?2
         )",
        params![id, now],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

pub(super) fn readers(conn: &Connection, now: i64) -> Result<WatchLeaseStatus, Error> {
    let (reader_id, stopped_at, released_at) = conn
        .query_row(
            "SELECT reader_id, stopped_at, released_at FROM watch_reader",
            [],
            |row| Ok((row.get::<_, Option<i64>>(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(error::sql)?;
    let mut query = conn
        .prepare(
            "SELECT id, seat, pid, heartbeat, expires_at FROM watch_participant
              WHERE id = ?1 OR expires_at > ?2 ORDER BY id",
        )
        .map_err(error::sql)?;
    let participants = query
        .query_map(params![reader_id, now], participant)
        .map_err(error::sql)?;
    let mut readers = WatchLeaseStatus {
        stopped_at,
        released_at,
        ..WatchLeaseStatus::default()
    };
    for row in participants {
        let entry = row.map_err(error::sql)?;
        if Some(entry.id) == reader_id {
            readers.reader = Some(entry);
        } else {
            readers.standbys.push(entry);
        }
    }
    Ok(readers)
}

pub(super) fn participant(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<WatchParticipant> {
    Ok(WatchParticipant {
        id: row.get(0)?,
        seat: row.get(1)?,
        pid: row.get(2)?,
        heartbeat: row.get(3)?,
        expires_at: row.get(4)?,
    })
}
