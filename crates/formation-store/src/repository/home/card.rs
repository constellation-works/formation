//! Group-scoped filed seat cards.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::{CardLine, FiledCard, GroupId};
use crate::error;

/// Seat card records visible in one group's snapshot.
pub struct GroupCardRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupCardRead<'_> {
    /// Read one seat's filed card in this group, if present.
    pub fn get(&self, seat: &str) -> Result<Option<FiledCard>, Error> {
        if self.available {
            get(self.conn, self.group_id, seat)
        } else {
            Ok(None)
        }
    }
}

/// Seat card mutations scoped to one group.
pub struct GroupCardMut<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupCardMut<'_> {
    /// Read the record in this group before a partial update.
    pub fn get(&self, seat: &str) -> Result<Option<FiledCard>, Error> {
        get(self.conn, self.group_id, seat)
    }

    /// Record who last changed the card in this group and when.
    pub fn stamp(&self, seat: &str, at: i64, by: &str) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO group_seat_card (group_id, seat, filed_at, filed_by)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(group_id, seat) DO UPDATE SET
                    filed_at = excluded.filed_at, filed_by = excluded.filed_by",
                params![self.group_id.as_str(), seat, at, by],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Set a line on a seat card in this group while retaining an existing line's position.
    pub fn set(&self, seat: &str, line: &CardLine) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO group_seat_card_line (group_id, seat, position, label, text)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(group_id, seat, label) DO UPDATE SET text = excluded.text",
                params![
                    self.group_id.as_str(),
                    seat,
                    line.position,
                    line.label,
                    line.text,
                ],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Remove a filed line from a seat card strictly within this group.
    pub fn remove(&self, seat: &str, label: &str) -> Result<(), Error> {
        self.conn
            .execute(
                "DELETE FROM group_seat_card_line
                  WHERE group_id = ?1 AND seat = ?2 AND label = ?3",
                params![self.group_id.as_str(), seat, label],
            )
            .map_err(error::sql)?;
        Ok(())
    }
}

fn get(conn: &Connection, group_id: &GroupId, seat: &str) -> Result<Option<FiledCard>, Error> {
    let stamp = conn
        .query_row(
            "SELECT filed_at, filed_by FROM group_seat_card WHERE group_id = ?1 AND seat = ?2",
            params![group_id.as_str(), seat],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error::sql)?;
    let Some((filed_at, filed_by)) = stamp else {
        return Ok(None);
    };
    let mut query = conn
        .prepare(
            "SELECT position, label, text FROM group_seat_card_line
              WHERE group_id = ?1 AND seat = ?2
              ORDER BY position ASC",
        )
        .map_err(error::sql)?;
    let lines = query
        .query_map(params![group_id.as_str(), seat], |row| {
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
