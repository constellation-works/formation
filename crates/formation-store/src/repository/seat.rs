//! Seat bindings and last-seen timestamps.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension};

use crate::contract::{Mailbox, SessionId};
use crate::error;

/// Seats visible in a committed read.
pub struct SeatsRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) has_session_column: bool,
    pub(crate) has_delivered: bool,
}

impl SeatsRead<'_> {
    /// Joined seats and their last presence, without reading mailbox counts.
    pub fn presence(&self) -> Result<Vec<(String, i64)>, Error> {
        let mut statement = self
            .conn
            .prepare("SELECT name, seen FROM seats")
            .map_err(error::sql)?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Whether a seat with this name has joined.
    pub fn contains(&self, name: &str) -> Result<bool, Error> {
        self.conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM seats WHERE name = ?)",
                [name],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// Look up the seat currently bound to `session`.
    pub fn by_session(&self, session: &SessionId) -> Result<Option<String>, Error> {
        if !self.has_session_column {
            return Ok(None);
        }

        self.conn
            .query_row(
                "SELECT name FROM seats WHERE session_id = ?1",
                [session.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(error::sql)
    }

    /// Return all seat names recorded in this room, ordered alphabetically.
    pub fn names(&self) -> Result<Vec<String>, Error> {
        let mut statement = self
            .conn
            .prepare("SELECT name FROM seats ORDER BY name")
            .map_err(error::sql)?;
        statement
            .query_map([], |row| row.get(0))
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Every joined seat with its undelivered and unacknowledged counts, ordered alphabetically.
    pub fn mailboxes(&self) -> Result<Vec<Mailbox>, Error> {
        let delivered = if self.has_delivered {
            "AND delivered IS NULL"
        } else {
            ""
        };
        let sql = format!(
            "SELECT name, seen,
                        (SELECT count(*) FROM messages
                          WHERE recipient = seats.name AND ack = 0 {delivered}),
                        (SELECT count(*) FROM messages
                          WHERE recipient = seats.name AND ack = 0)
                   FROM seats ORDER BY name"
        );
        let mut statement = self.conn.prepare(&sql).map_err(error::sql)?;
        statement
            .query_map([], |row| {
                Ok(Mailbox {
                    name: row.get(0)?,
                    undelivered: row.get(2)?,
                    unacknowledged: row.get(3)?,
                    seen: row.get(1)?,
                })
            })
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }
}
