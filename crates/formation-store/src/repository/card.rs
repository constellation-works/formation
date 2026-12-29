//! Read the filed lines of a seat card.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension};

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
