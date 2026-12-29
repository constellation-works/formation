//! Room rule and house subject queries and row mapping.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row};

use crate::contract::{HouseSubject, RuleLifetime, RuleOrigin, RuleRecord};
use crate::error;

pub(super) const SELECT_COLUMNS: &str = "seq, id, rule, targets, workspaces, about, source, \
    supersedes, instead_of, beside, enforced_by, lifetime, origin, entered_by, entered_at, \
    entered_at_ns, retired_at, retired_by";

/// Read house subjects and room rules in a committed snapshot.
pub struct RuleRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
}

impl RuleRead<'_> {
    /// Subjects declared in the loaded house catalog, ordered by name.
    pub fn subjects(&self) -> Result<Vec<HouseSubject>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        subjects(self.conn)
    }

    /// Active (non-retired) rules ordered by insertion sequence ascending.
    pub fn active(&self) -> Result<Vec<RuleRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_rules(
            self.conn,
            &format!(
                "SELECT {SELECT_COLUMNS} FROM room_rule WHERE retired_at IS NULL ORDER BY seq ASC"
            ),
        )
    }

    /// Retired rules ordered by retirement sequence ascending.
    pub fn retired(&self) -> Result<Vec<RuleRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_rules(
            self.conn,
            &format!(
                "SELECT {SELECT_COLUMNS} FROM room_rule \
                  WHERE retired_at IS NOT NULL ORDER BY seq ASC"
            ),
        )
    }

    /// Look up one rule by id: active first, then most recently retired.
    pub fn get(&self, id: &str) -> Result<Option<RuleRecord>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT {SELECT_COLUMNS} FROM room_rule WHERE id = ?1 \
                      ORDER BY (retired_at IS NOT NULL) ASC, seq DESC LIMIT 1"
                ),
                [id],
                map_row,
            )
            .optional()
            .map_err(error::sql)
    }
}

fn subjects(conn: &Connection) -> Result<Vec<HouseSubject>, Error> {
    let mut stmt = conn
        .prepare("SELECT name, covers FROM room_house_subject ORDER BY name ASC")
        .map_err(error::sql)?;
    stmt.query_map([], house_subject)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}

pub(super) fn house_subject(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<HouseSubject> {
    Ok(HouseSubject {
        name: row.get(0)?,
        covers: row.get(1)?,
    })
}

fn select_rules(conn: &Connection, sql: &str) -> Result<Vec<RuleRecord>, Error> {
    let mut stmt = conn.prepare(sql).map_err(error::sql)?;
    stmt.query_map([], map_row)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}

pub(super) fn map_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RuleRecord> {
    let lifetime_raw: String = row.get(11)?;
    let origin_raw: String = row.get(12)?;
    let lifetime = RuleLifetime::from_wire(&lifetime_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            11,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid rule lifetime: {lifetime_raw}").into(),
        )
    })?;
    let origin = RuleOrigin::from_wire(&origin_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            12,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid rule origin: {origin_raw}").into(),
        )
    })?;
    Ok(RuleRecord {
        seq: row.get(0)?,
        id: row.get(1)?,
        rule: row.get(2)?,
        to: decode_list(row, 3)?,
        workspaces: decode_list(row, 4)?,
        about: decode_list(row, 5)?,
        source: row.get(6)?,
        supersedes: decode_list(row, 7)?,
        instead_of: decode_list(row, 8)?,
        beside: decode_list(row, 9)?,
        enforced_by: row.get(10)?,
        lifetime,
        origin,
        entered_by: row.get(13)?,
        entered_at: row.get(14)?,
        entered_at_ns: row.get(15)?,
        retired_at: row.get(16)?,
        retired_by: row.get(17)?,
    })
}

fn decode_list(row: &Row<'_>, index: usize) -> cw_sqlite::rusqlite::Result<Vec<String>> {
    let raw: String = row.get(index)?;
    serde_json::from_str(&raw).map_err(|source| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            index,
            cw_sqlite::rusqlite::types::Type::Text,
            Box::new(source),
        )
    })
}
