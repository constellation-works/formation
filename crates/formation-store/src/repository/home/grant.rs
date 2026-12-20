//! Group-scoped authority grants, withholds and house class catalog.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::contract::{
    GrantEffect, GrantLifetime, GrantOrigin, GrantRecord, GrantTargetKind, GroupId, HouseClass,
    NewGrant, RevokeStatus,
};
use crate::error;
use crate::error::Failure;

const ALL_WORKSPACES: &str = "all";

const SELECT_COLUMNS: &str = "id, effect, target_kind, target, class, workspace, limit_text, \
    lifetime, source, entered_by, entered_at, entered_at_ns, revoked_at, revoked_by, origin";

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

    /// Revoke every active house entry in this group and return how many were revoked.
    pub fn revoke_house(&self, revoked_by: Option<&str>, revoked_at: i64) -> Result<usize, Error> {
        self.conn
            .execute(
                "UPDATE group_grant SET revoked_at = ?2, revoked_by = ?3
                  WHERE group_id = ?1 AND origin = 'house_file' AND revoked_at IS NULL",
                params![self.group_id.as_str(), revoked_at, revoked_by],
            )
            .map_err(error::sql)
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

/// Endpoint side checked during delegated cross-group transfer authorization.
#[derive(Clone, Copy, Debug)]
pub(super) enum TransferEndpoint {
    Source,
    Destination,
}

impl TransferEndpoint {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Destination => "destination",
        }
    }
}

fn format_workspaces(workspaces: &[&str]) -> String {
    workspaces
        .iter()
        .map(|ws| format!("`{ws}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Verify that `grant_id` is an active, un-withheld day grant in `group_id` covering `actor`,
/// `required_class`, and every workspace in `target_workspaces`.
pub(super) fn verify_active_grant_for_actor(
    conn: &Connection,
    endpoint: TransferEndpoint,
    group_id: &GroupId,
    grant_id: i64,
    actor: &str,
    required_class: &str,
    target_workspaces: &[&str],
) -> Result<GrantRecord, Error> {
    let ep = endpoint.as_str();
    let workspaces = format_workspaces(target_workspaces);
    let grant = conn
        .query_row(
            &format!("SELECT {SELECT_COLUMNS} FROM group_grant WHERE group_id = ?1 AND id = ?2"),
            params![group_id.as_str(), grant_id],
            map_row,
        )
        .optional()
        .map_err(error::sql)?
        .ok_or_else(|| {
            Failure::TransferUnauthorized(format!(
                "{ep} grant #{grant_id} does not exist in group `{group_id}` \
                 for class `{required_class}` and workspace(s) {workspaces}"
            ))
        })?;

    if grant.revoked_at.is_some()
        || grant.effect != GrantEffect::Grant
        || grant.lifetime != GrantLifetime::Day
        || grant.origin != GrantOrigin::Room
    {
        let status = if grant.revoked_at.is_some() {
            "revoked"
        } else {
            "ineligible"
        };
        return Err(Failure::TransferUnauthorized(format!(
            "{ep} grant #{grant_id} in group `{group_id}` is not an active day room grant \
             (status `{status}`, effect `{}`, lifetime `{}`, origin `{}`) \
             for class `{required_class}` and workspace(s) {workspaces}",
            grant.effect.as_str(),
            grant.lifetime.as_str(),
            grant.origin.as_str(),
        ))
        .into());
    }

    if target_workspaces.is_empty() {
        return Err(Failure::TransferUnauthorized(format!(
            "{ep} grant #{grant_id} in group `{group_id}` has no target workspaces \
             to authorize for class `{required_class}`"
        ))
        .into());
    }
    if grant.class != required_class {
        return Err(Failure::TransferUnauthorized(format!(
            "{ep} grant #{grant_id} in group `{group_id}` covers class `{}` \
             and does not cover required class `{required_class}` \
             for workspace(s) {workspaces}",
            grant.class,
        ))
        .into());
    }
    if grant.workspace != ALL_WORKSPACES {
        let missing: Vec<&str> = target_workspaces
            .iter()
            .copied()
            .filter(|target| *target != grant.workspace)
            .collect();
        if !missing.is_empty() {
            let msg = if missing.len() == target_workspaces.len() {
                format!(
                    "{ep} grant #{grant_id} in group `{group_id}` covers workspace `{}` \
                     and does not cover required workspace(s) {workspaces} \
                     for class `{required_class}`",
                    grant.workspace,
                )
            } else {
                format!(
                    "{ep} grant #{grant_id} in group `{group_id}` covers workspace `{}` \
                     and does not cover required workspace(s) {workspaces} \
                     (missing {}) for class `{required_class}`",
                    grant.workspace,
                    format_workspaces(&missing),
                )
            };
            return Err(Failure::TransferUnauthorized(msg).into());
        }
    }

    let actor_retired: bool = conn
        .query_row(
            "SELECT EXISTS (
                SELECT 1 FROM group_seat
                 WHERE group_id = ?1 AND name = ?2 AND retired_at IS NOT NULL
             )",
            params![group_id.as_str(), actor],
            |row| row.get(0),
        )
        .map_err(error::sql)?;
    if actor_retired {
        return Err(Failure::TransferUnauthorized(format!(
            "acting seat `{actor}` in {ep} group `{group_id}` is retired \
             (grant #{grant_id}, class `{required_class}`, workspace(s) {workspaces})"
        ))
        .into());
    }

    let actor_role: Option<String> = conn
        .query_row(
            "SELECT role FROM group_roster_seat WHERE group_id = ?1 AND name = ?2",
            params![group_id.as_str(), actor],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?;

    let matches_actor = match grant.target_kind {
        GrantTargetKind::Seat => grant.target == actor,
        GrantTargetKind::Rank => actor_role.as_deref() == Some(grant.target.as_str()),
    };
    if !matches_actor {
        let role_note = actor_role
            .as_deref()
            .map_or_else(|| "none".to_owned(), |role| format!("`{role}`"));
        return Err(Failure::TransferUnauthorized(format!(
            "{ep} grant #{grant_id} in group `{group_id}` targets {} `{}` \
             and does not cover acting seat `{actor}` (role {role_note}) \
             for class `{required_class}` and workspace(s) {workspaces}",
            grant.target_kind.as_str(),
            grant.target,
        ))
        .into());
    }

    let mut stmt = conn
        .prepare(
            "SELECT workspace FROM group_grant
              WHERE group_id = ?1
                AND revoked_at IS NULL
                AND effect = 'withhold'
                AND class = ?2
                AND (
                    (target_kind = 'seat' AND target = ?3)
                    OR (?4 IS NOT NULL AND target_kind = 'rank' AND target = ?4)
                )",
        )
        .map_err(error::sql)?;
    let withholds = stmt
        .query_map(
            params![group_id.as_str(), required_class, actor, actor_role],
            |row| row.get::<_, String>(0),
        )
        .map_err(error::sql)?;
    for row in withholds {
        let withheld_workspace = row.map_err(error::sql)?;
        if withheld_workspace == ALL_WORKSPACES
            || target_workspaces
                .iter()
                .any(|&target| target == ALL_WORKSPACES || target == withheld_workspace)
        {
            return Err(Failure::TransferUnauthorized(format!(
                "authority for acting seat `{actor}` is withheld in {ep} group `{group_id}` \
                 on class `{required_class}` workspace `{withheld_workspace}` \
                 (grant #{grant_id}, required workspace(s) {workspaces})"
            ))
            .into());
        }
    }

    Ok(grant)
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
    stmt.query_map([group_id.as_str()], |row| {
        Ok(HouseClass {
            name: row.get(0)?,
            covers: row.get(1)?,
            holder: row.get(2)?,
            note: row.get(3)?,
        })
    })
    .map_err(error::sql)?
    .collect::<Result<_, _>>()
    .map_err(error::sql)
}

fn map_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<GrantRecord> {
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
