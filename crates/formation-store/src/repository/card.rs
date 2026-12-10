//! Read and edit the filed lines of a seat card.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::{CardLine, FiledCard};
use crate::error;

/// Card records visible to a reader.
pub struct CardRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
}

impl CardRead<'_> {
    /// Read the record, if present. Older rooms have no card records.
    pub fn get(&self, seat: &str) -> Result<Option<FiledCard>, Error> {
        if self.available {
            get(self.conn, seat)
        } else {
            Ok(None)
        }
    }
}

/// Card records inside one write transaction.
pub struct CardMut<'a> {
    pub(crate) conn: &'a Connection,
}

impl CardMut<'_> {
    /// Read the record before a partial update.
    pub fn get(&self, seat: &str) -> Result<Option<FiledCard>, Error> {
        get(self.conn, seat)
    }

    /// Record who last changed the card and when.
    pub fn stamp(&self, seat: &str, at: i64, by: &str) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO seat_card (seat, filed_at, filed_by) VALUES (?1, ?2, ?3)
                 ON CONFLICT(seat) DO UPDATE SET
                    filed_at = excluded.filed_at, filed_by = excluded.filed_by",
                params![seat, at, by],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Set a line while retaining an existing line's position.
    pub fn set(&self, seat: &str, line: &CardLine) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO seat_card_line (seat, position, label, text) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(seat, label) DO UPDATE SET text = excluded.text",
                params![seat, line.position, line.label, line.text],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Remove a filed line.
    pub fn remove(&self, seat: &str, label: &str) -> Result<(), Error> {
        self.conn
            .execute(
                "DELETE FROM seat_card_line WHERE seat = ?1 AND label = ?2",
                params![seat, label],
            )
            .map_err(error::sql)?;
        Ok(())
    }
}

fn get(conn: &Connection, seat: &str) -> Result<Option<FiledCard>, Error> {
    let stamp = conn
        .query_row(
            "SELECT filed_at, filed_by FROM seat_card WHERE seat = ?1",
            [seat],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error::sql)?;
    let Some((filed_at, filed_by)) = stamp else {
        return Ok(None);
    };

    let mut query = conn
        .prepare(
            "SELECT position, label, text FROM seat_card_line WHERE seat = ?1 ORDER BY position",
        )
        .map_err(error::sql)?;
    let lines = query
        .query_map([seat], |row| {
            Ok(CardLine {
                position: row.get(0)?,
                label: row.get(1)?,
                text: row.get(2)?,
            })
        })
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)?;
    Ok(Some(FiledCard {
        filed_at,
        filed_by,
        lines,
    }))
}
