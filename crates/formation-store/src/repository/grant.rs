//! Room grant queries and row mapping.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, Row};

use crate::contract::{
    GrantEffect, GrantLifetime, GrantOrigin, GrantRecord, GrantTargetKind, HouseClass,
};
use crate::error;

pub(super) const SELECT_COLUMNS: &str = "id, effect, target_kind, target, class, workspace, \
    limit_text, lifetime, source, entered_by, entered_at, entered_at_ns, revoked_at, \
    revoked_by, origin";

/// The same columns for a room from before the house grants file, where every grant is the room's.
const SELECT_COLUMNS_ROOM_ONLY: &str = "id, effect, target_kind, target, class, workspace, \
    limit_text, lifetime, source, entered_by, entered_at, entered_at_ns, revoked_at, revoked_by, \
    'room'";

/// Read room grants in a committed snapshot.
pub struct GrantRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
    pub(crate) house: bool,
}

impl GrantRead<'_> {
    /// Active (non-revoked) grants ordered by id ascending.
    pub fn active(&self) -> Result<Vec<GrantRecord>, Error> {
        self.records(false)
    }

    /// Every stored row, including inactive entries from earlier room formats.
    pub fn history(&self) -> Result<Vec<GrantRecord>, Error> {
        self.records(true)
    }

    /// Classes the house grants file added, ordered by name.
    pub fn house_classes(&self) -> Result<Vec<HouseClass>, Error> {
        if !self.house {
            return Ok(Vec::new());
        }
        house_classes(self.conn)
    }

    fn records(&self, history: bool) -> Result<Vec<GrantRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let columns = if self.house {
            SELECT_COLUMNS
        } else {
            SELECT_COLUMNS_ROOM_ONLY
        };
        // Old rooms can be read before the first write migrates them.
        let eligible = if history {
            ""
        } else if self.house {
            "WHERE revoked_at IS NULL AND (effect = 'withhold' OR (lifetime = 'day' AND origin = 'room'))"
        } else {
            "WHERE revoked_at IS NULL AND (effect = 'withhold' OR lifetime = 'day')"
        };
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {columns} FROM room_grant {eligible} ORDER BY id ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([], map_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }
}

fn house_classes(conn: &Connection) -> Result<Vec<HouseClass>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT name, covers,
                  CASE WHEN holder IN ('admiral', 'general') THEN holder ELSE 'nobody' END,
                  note FROM room_house_catalog ORDER BY name ASC",
        )
        .map_err(error::sql)?;
    stmt.query_map([], house_class)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}

pub(super) fn house_class(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<HouseClass> {
    Ok(HouseClass {
        name: row.get(0)?,
        covers: row.get(1)?,
        holder: row.get(2)?,
        note: row.get(3)?,
    })
}

pub(super) fn map_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<GrantRecord> {
    let effect_raw: String = row.get(1)?;
    let target_kind_raw: String = row.get(2)?;
    let lifetime_raw: String = row.get(7)?;
    let origin_raw: String = row.get(14)?;
    let effect = GrantEffect::from_wire(&effect_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            1,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid grant effect: {effect_raw}").into(),
        )
    })?;
    let target_kind = GrantTargetKind::from_wire(&target_kind_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            2,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid grant target_kind: {target_kind_raw}").into(),
        )
    })?;
    let lifetime = GrantLifetime::from_wire(&lifetime_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            7,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid grant lifetime: {lifetime_raw}").into(),
        )
    })?;
    let origin = GrantOrigin::from_wire(&origin_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            14,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid grant origin: {origin_raw}").into(),
        )
    })?;
    Ok(GrantRecord {
        id: row.get(0)?,
        effect,
        target_kind,
        target: row.get(3)?,
        class: row.get(4)?,
        workspace: row.get(5)?,
        limit: row.get(6)?,
        lifetime,
        origin,
        source: row.get(8)?,
        entered_by: row.get(9)?,
        entered_at: row.get(10)?,
        entered_at_ns: row.get(11)?,
        revoked_at: row.get(12)?,
        revoked_by: row.get(13)?,
    })
}
