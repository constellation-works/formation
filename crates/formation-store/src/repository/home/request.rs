//! Group-scoped request rows, advice, settlements and standing rulings.

use cw_base::Error;
use cw_sqlite::rusqlite::types::Type;
use cw_sqlite::rusqlite::{Connection, Error as SqlError, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use time::OffsetDateTime;

use crate::contract::{GroupId, Request, RequestSettlement, RequestState};
use crate::error;
use crate::error::Failure;

const COLUMNS: &str = "id, asker, class, workspace, record, ask, options, recommendation,
    blocking, opened_at, updated_at, holder, settlement, advice, overturned, binds";

/// Requests visible in one group's committed snapshot.
pub struct GroupRequestRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupRequestRead<'_> {
    /// Look up one request strictly within this group.
    pub fn get(&self, id: &str) -> Result<Option<Request>, Error> {
        if !self.available {
            return Ok(None);
        }
        load_request(self.conn, self.group_id, id)
    }

    /// Read this group's requests in creation order, newest first.
    pub fn list(&self) -> Result<Vec<Request>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let query = format!(
            "SELECT {COLUMNS} FROM group_request
              WHERE group_id = ?1
              ORDER BY opened_at DESC, id ASC"
        );
        let mut stmt = self.conn.prepare(&query).map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], decode)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Standing settled rulings on `record` strictly within this group, newest settlement first.
    pub fn standing_rulings(&self, record: &str) -> Result<Vec<Request>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        standing_rulings(self.conn, self.group_id, record)
    }
}

/// Group-scoped request mutations inside one write transaction.
pub struct GroupRequestMut<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupRequestMut<'_> {
    /// Generate a random suffix so identifiers can survive an explicit cross-group transfer.
    pub fn new_suffix(&self) -> Result<String, Error> {
        self.conn
            .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
            .map_err(error::sql)
    }

    /// Look up one request in this group inside this write transaction.
    pub fn get(&self, id: &str) -> Result<Option<Request>, Error> {
        load_request(self.conn, self.group_id, id)
    }

    /// Read this group's requests inside this write transaction, newest first.
    pub fn list(&self) -> Result<Vec<Request>, Error> {
        GroupRequestRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
        }
        .list()
    }

    /// Standing settled rulings on `record` strictly within this group, newest settlement first.
    pub fn standing_rulings(&self, record: &str) -> Result<Vec<Request>, Error> {
        standing_rulings(self.conn, self.group_id, record)
    }

    /// Insert a new request strictly within this group; duplicate IDs in this group are refused.
    pub fn insert(&self, request: &Request) -> Result<(), Error> {
        insert_request(self.conn, self.group_id, request)
    }

    /// Update advice, holder or settlement on a request belonging to this group.
    pub fn update(&self, request: &Request) -> Result<(), Error> {
        let (holder, settlement) = state_parts(&request.state)?;
        let changed = self
            .conn
            .execute(
                "UPDATE group_request
                    SET updated_at = ?3, holder = ?4, settlement = ?5,
                        advice = ?6, overturned = ?7
                  WHERE group_id = ?1 AND id = ?2",
                params![
                    self.group_id.as_str(),
                    request.id,
                    encode_time(request.updated_at)?,
                    holder,
                    settlement,
                    encode(&request.advice)?,
                    encode(&request.overturned)?,
                ],
            )
            .map_err(error::sql)?;
        if changed == 0 {
            return Err(Failure::RequestNotFound(request.id.clone()).into());
        }
        Ok(())
    }
}

pub(super) fn load_request(
    conn: &Connection,
    group_id: &GroupId,
    id: &str,
) -> Result<Option<Request>, Error> {
    let query = format!("SELECT {COLUMNS} FROM group_request WHERE group_id = ?1 AND id = ?2");
    conn.query_row(&query, params![group_id.as_str(), id], decode)
        .optional()
        .map_err(error::sql)
}

pub(super) fn insert_request(
    conn: &Connection,
    group_id: &GroupId,
    request: &Request,
) -> Result<(), Error> {
    let (holder, settlement) = state_parts(&request.state)?;
    let binds = if request.binds.is_empty() {
        encode(&[&request.workspace])?
    } else {
        encode(&request.binds)?
    };
    conn.execute(
        &format!(
            "INSERT INTO group_request (group_id, {COLUMNS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)"
        ),
        params![
            group_id.as_str(),
            request.id,
            request.asker,
            request.class,
            request.workspace,
            request.record,
            request.ask,
            encode(&request.options)?,
            request.recommendation,
            request.blocking,
            encode_time(request.opened_at)?,
            encode_time(request.updated_at)?,
            holder,
            settlement,
            encode(&request.advice)?,
            encode(&request.overturned)?,
            binds,
        ],
    )
    .map(|_| ())
    .map_err(error::sql)
}

pub(super) fn delete_request(conn: &Connection, group_id: &GroupId, id: &str) -> Result<(), Error> {
    let deleted = conn
        .execute(
            "DELETE FROM group_request WHERE group_id = ?1 AND id = ?2",
            params![group_id.as_str(), id],
        )
        .map_err(error::sql)?;
    if deleted == 0 {
        return Err(Failure::RequestNotFound(id.to_owned()).into());
    }
    Ok(())
}

fn standing_rulings(
    conn: &Connection,
    group_id: &GroupId,
    record: &str,
) -> Result<Vec<Request>, Error> {
    let query = format!(
        "SELECT {COLUMNS} FROM group_request
          WHERE group_id = ?1 AND record = ?2 AND settlement IS NOT NULL"
    );
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let mut rulings = stmt
        .query_map(params![group_id.as_str(), record], decode)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rulings
        .sort_by(|left, right| (settled_at(right), &right.id).cmp(&(settled_at(left), &left.id)));
    Ok(rulings)
}

fn settled_at(request: &Request) -> Option<OffsetDateTime> {
    match &request.state {
        RequestState::Settled(settlement) => Some(settlement.at),
        RequestState::Open { .. } => None,
    }
}

fn decode(row: &Row<'_>) -> Result<Request, SqlError> {
    let settlement = row
        .get::<_, Option<String>>(12)?
        .map(|raw| decode_json::<RequestSettlement>(&raw, 12))
        .transpose()?;
    let state = match settlement {
        Some(settlement) => RequestState::Settled(settlement),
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

fn state_parts(state: &RequestState) -> Result<(Option<&str>, Option<String>), Error> {
    match state {
        RequestState::Open { holder } => Ok((holder.as_deref(), None)),
        RequestState::Settled(settlement) => Ok((None, Some(encode(settlement)?))),
    }
}

fn encode(value: &impl Serialize) -> Result<String, Error> {
    serde_json::to_string(value)
        .map_err(Failure::RequestEncode)
        .map_err(Into::into)
}

fn decode_json<T: DeserializeOwned>(raw: &str, index: usize) -> Result<T, SqlError> {
    serde_json::from_str(raw)
        .map_err(|error| SqlError::FromSqlConversionFailure(index, Type::Text, Box::new(error)))
}

fn encode_time(value: OffsetDateTime) -> Result<i64, Error> {
    i64::try_from(value.unix_timestamp_nanos())
        .map_err(|error| Failure::RequestTimestamp(error).into())
}

fn decode_time(row: &Row<'_>, index: usize) -> Result<OffsetDateTime, SqlError> {
    let nanos: i64 = row.get(index)?;
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(nanos))
        .map_err(|error| SqlError::FromSqlConversionFailure(index, Type::Integer, Box::new(error)))
}
