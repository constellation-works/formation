//! Group-scoped authority grants, withholds and house class catalog.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::{GrantRecord, GroupId, HouseClass, NewGrant, RevokeStatus};
use crate::error;
use crate::repository::grant::{SELECT_COLUMNS, house_class, map_row};

/// Read grants and house classes visible in one group's snapshot.
pub struct GroupGrantRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupGrantRead<'_> {
    /// Active (non-revoked) eligible grants and withholds in this group, ordered by id ascending.
    pub fn active(&self) -> Result<Vec<GrantRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {SELECT_COLUMNS} FROM group_grant
                  WHERE group_id = ?1
                    AND revoked_at IS NULL
                    AND (effect = 'withhold' OR (lifetime = 'day' AND origin = 'room'))
                  ORDER BY id ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], map_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Every stored entry for this group, including replaced and revoked rows.
    pub fn history(&self) -> Result<Vec<GrantRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {SELECT_COLUMNS} FROM group_grant WHERE group_id = ?1 ORDER BY id ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], map_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Classes the house grants file added to this group, ordered by name.
    pub fn house_classes(&self) -> Result<Vec<HouseClass>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        house_classes(self.conn, self.group_id)
    }
}

/// Group-scoped authority grant mutations inside one write transaction.
pub struct GroupGrantMut<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupGrantMut<'_> {
    /// Active (non-revoked) grants and withholds in this group, ordered by id ascending.
    pub fn active(&self) -> Result<Vec<GrantRecord>, Error> {
        GroupGrantRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
        }
        .active()
    }

    /// Classes the house grants file added to this group, ordered by name.
    pub fn house_classes(&self) -> Result<Vec<HouseClass>, Error> {
        house_classes(self.conn, self.group_id)
    }

    /// Replace the house classes stored for this group without touching other groups.
    pub fn replace_house_classes(&self, classes: &[HouseClass]) -> Result<(), Error> {
        self.conn
            .execute(
                "DELETE FROM group_house_catalog WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        for class in classes {
            self.conn
                .execute(
                    "INSERT INTO group_house_catalog (group_id, name, covers, holder, note)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        self.group_id.as_str(),
                        class.name,
                        class.covers,
                        class.holder,
                        class.note,
                    ],
                )
                .map_err(error::sql)?;
        }
        Ok(())
    }

    /// Retire the house rows omitted from a replacement catalog.
    pub fn retire_house_entries(&self, ids: &[i64], actor: &str, at: i64) -> Result<(), Error> {
        let mut stmt = self
            .conn
            .prepare(
                "UPDATE group_grant SET revoked_at = ?2, revoked_by = ?3
             WHERE group_id = ?1 AND origin = 'house_file' AND revoked_at IS NULL AND id = ?4",
            )
            .map_err(error::sql)?;
        for id in ids {
            stmt.execute(params![self.group_id.as_str(), at, actor, id])
                .map_err(error::sql)?;
        }
        Ok(())
    }

    /// Insert a new grant or withhold into this group with a per-group monotonic ID.
    pub fn insert(&self, entry: &NewGrant<'_>) -> Result<GrantRecord, Error> {
        let id = super::next_grant_id(self.conn, self.group_id)?;
        self.conn
            .execute(
                "INSERT INTO group_grant(
                    group_id, id, effect, target_kind, target, class, workspace, limit_text,
                    lifetime, source, entered_by, entered_at, entered_at_ns, origin
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    self.group_id.as_str(),
                    id,
                    entry.effect.as_str(),
                    entry.target_kind.as_str(),
                    entry.target,
                    entry.class,
                    entry.workspace,
                    entry.limit,
                    entry.lifetime.as_str(),
                    entry.source,
                    entry.entered_by,
                    entry.entered_at,
                    entry.entered_at_ns,
                    entry.origin.as_str(),
                ],
            )
            .map_err(error::sql)?;
        Ok(GrantRecord {
            id,
            effect: entry.effect,
            target_kind: entry.target_kind,
            target: entry.target.to_owned(),
            class: entry.class.to_owned(),
            workspace: entry.workspace.to_owned(),
            limit: entry.limit.map(str::to_owned),
            lifetime: entry.lifetime,
            origin: entry.origin,
            source: entry.source.to_owned(),
            entered_by: entry.entered_by.map(str::to_owned),
            entered_at: entry.entered_at,
            entered_at_ns: entry.entered_at_ns,
            revoked_at: None,
            revoked_by: None,
        })
    }

    /// Mark an active grant in this group revoked, or distinguish already-revoked from missing.
    pub fn revoke(
        &self,
        id: i64,
        revoked_by: Option<&str>,
        revoked_at: i64,
    ) -> Result<RevokeStatus, Error> {
        let Some(existing) = self
            .conn
            .query_row(
                &format!(
                    "SELECT {SELECT_COLUMNS} FROM group_grant WHERE group_id = ?1 AND id = ?2"
                ),
                params![self.group_id.as_str(), id],
                map_row,
            )
            .optional()
            .map_err(error::sql)?
        else {
            return Ok(RevokeStatus::NotFound);
        };
        if existing.revoked_at.is_some() {
            return Ok(RevokeStatus::AlreadyRevoked);
        }
        self.conn
            .execute(
                "UPDATE group_grant SET revoked_at = ?3, revoked_by = ?4
                  WHERE group_id = ?1 AND id = ?2",
                params![self.group_id.as_str(), id, revoked_at, revoked_by],
            )
            .map_err(error::sql)?;
        Ok(RevokeStatus::Revoked(Box::new(GrantRecord {
            revoked_at: Some(revoked_at),
            revoked_by: revoked_by.map(str::to_owned),
            ..existing
        })))
    }
}

fn house_classes(conn: &Connection, group_id: &GroupId) -> Result<Vec<HouseClass>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT name, covers,
                    CASE WHEN holder IN ('admiral', 'general') THEN holder ELSE 'nobody' END,
                    note
               FROM group_house_catalog
              WHERE group_id = ?1
              ORDER BY name ASC",
        )
        .map_err(error::sql)?;
    stmt.query_map([group_id.as_str()], house_class)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}
