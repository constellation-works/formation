//! Room request rows and their stored options, advice and settlement.

use cw_base::Error;
use cw_sqlite::rusqlite::types::Type;
use cw_sqlite::rusqlite::{Connection, Error as SqlError, OptionalExtension, Row};
use serde::de::DeserializeOwned;
use time::OffsetDateTime;

use crate::contract::{Request, RequestSettlement, RequestState};
use crate::error;

pub(super) const COLUMNS: &str =
    "id, asker, class, workspace, record, ask, options, recommendation,
    blocking, opened_at, updated_at, holder, settlement, advice, overturned, binds";

/// Requests visible in a room snapshot.
pub struct RequestRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
    pub(crate) history: bool,
    pub(crate) binds: bool,
}

impl RequestRead<'_> {
    /// Look up a request in this room. Rooms predating requests have no records.
    pub fn get(&self, id: &str) -> Result<Option<Request>, Error> {
        if !self.available {
            return Ok(None);
        }
        let query = format!("SELECT {} FROM room_request WHERE id = ?", self.columns());
        self.conn
            .query_row(&query, [id], decode)
            .optional()
            .map_err(error::sql)
    }

    /// Read the room's requests in creation order, newest first.
    pub fn list(&self) -> Result<Vec<Request>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let query = format!(
            "SELECT {} FROM room_request ORDER BY opened_at DESC, id",
            self.columns()
        );
        let mut statement = self.conn.prepare(&query).map_err(error::sql)?;
        statement
            .query_map([], decode)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    fn columns(&self) -> &'static str {
        match (self.history, self.binds) {
            (true, true) => COLUMNS,
            (true, false) => {
                "id, asker, class, workspace, record, ask, options, recommendation,
                 blocking, opened_at, updated_at, holder, settlement, advice, overturned, '[]'"
            }
            (false, _) => {
                "id, asker, class, workspace, record, ask, options, recommendation,
                 blocking, opened_at, updated_at, holder, settlement, advice, '[]', '[]'"
            }
        }
    }
}

pub(super) fn decode(row: &Row<'_>) -> Result<Request, SqlError> {
    let settlement = row
        .get::<_, Option<String>>(12)?
        .map(|raw| decode_json::<RequestSettlement>(&raw, 12))
        .transpose()?;
    let state = match settlement {
        Some(settlement) => RequestState::Settled(Box::new(settlement)),
        None => RequestState::Open {
            holder: row.get(11)?,
        },
    };

    let workspace: String = row.get(3)?;
    let mut binds: Vec<String> = decode_json(&row.get::<_, String>(15)?, 15)?;
    if binds.is_empty() {
        binds.push(workspace.clone());
    }

    Ok(Request {
        id: row.get(0)?,
        asker: row.get(1)?,
        class: row.get(2)?,
        workspace,
        binds,
        record: row.get(4)?,
        ask: row.get(5)?,
        options: decode_json(&row.get::<_, String>(6)?, 6)?,
        recommendation: row.get(7)?,
        blocking: row.get(8)?,
        opened_at: decode_time(row, 9)?,
        updated_at: decode_time(row, 10)?,
        state,
        advice: decode_json(&row.get::<_, String>(13)?, 13)?,
        overturned: decode_json(&row.get::<_, String>(14)?, 14)?,
    })
}

fn decode_json<T: DeserializeOwned>(raw: &str, index: usize) -> Result<T, SqlError> {
    serde_json::from_str(raw)
        .map_err(|error| SqlError::FromSqlConversionFailure(index, Type::Text, Box::new(error)))
}

fn decode_time(row: &Row<'_>, index: usize) -> Result<OffsetDateTime, SqlError> {
    let nanos: i64 = row.get(index)?;
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(nanos))
        .map_err(|error| SqlError::FromSqlConversionFailure(index, Type::Integer, Box::new(error)))
}
