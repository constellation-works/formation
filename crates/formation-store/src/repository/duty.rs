//! Group-scoped duty evidence in append order.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, params};

use crate::contract::GroupId;
use crate::contract::duty::Event;
use crate::error::{self, Failure};

pub(super) fn history(conn: &Connection, id: &GroupId, seat: &str) -> Result<Vec<Event>, Error> {
    let mut stmt = conn
        .prepare("SELECT event FROM group_duty_event WHERE group_id=?1 AND seat=?2 ORDER BY seq")
        .map_err(error::sql)?;
    let rows = stmt
        .query_map(params![id.as_str(), seat], |row| row.get::<_, String>(0))
        .map_err(error::sql)?;
    let mut events = Vec::new();
    for row in rows {
        events.push(
            serde_json::from_str(&row.map_err(error::sql)?)
                .map_err(|source| Failure::HomeCorrupt(format!("invalid duty event: {source}")))?,
        );
    }
    Ok(events)
}

pub(super) fn append(
    conn: &Connection,
    id: &GroupId,
    seat: &str,
    expected: &[Event],
    event: &Event,
) -> Result<bool, Error> {
    if history(conn, id, seat)? != expected {
        return Ok(false);
    }
    let encoded = serde_json::to_string(event).map_err(Failure::from)?;
    conn.execute(
        "INSERT INTO group_duty_event(group_id,seat,seq,event) VALUES(?1,?2,?3,?4)",
        params![
            id.as_str(),
            seat,
            i64::try_from(expected.len())
                .map_err(|_| Failure::HomeCorrupt("duty sequence overflow".to_owned()))?,
            encoded
        ],
    )
    .map_err(error::sql)?;
    Ok(true)
}
