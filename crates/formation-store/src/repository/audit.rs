//! Read first-join metadata from legacy room audit events.

use cw_sqlite::rusqlite::{Connection, OptionalExtension};

use crate::error;

pub(super) fn first_join(conn: &Connection) -> Result<Option<String>, cw_base::Error> {
    conn.query_row(
        "SELECT json_extract(event, '$.at') FROM audit
         WHERE json_extract(event, '$.command') = 'mail join'
           AND json_extract(event, '$.status') = 'success'
         ORDER BY seq LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
    .map_err(error::sql)
}
