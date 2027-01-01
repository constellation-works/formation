//! Group-scoped deployed unit lifecycle records and temporary private subagent helpers.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::contract::roster::{PlatoonMode, UnitKind};
use crate::contract::{
    GroupId, GroupUnitPrivateRecord, GroupUnitRecord, NewGroupUnit, NewGroupUnitPrivate,
    PrivateStatus, RetireGroupUnit, UpdateGroupUnit, UpdateGroupUnitPrivate,
};
use crate::error;
use crate::error::Failure;

const UNIT_COLUMNS: &str = "unit_id, kind, parent_id, commander_seat, repo, provider, mode,
    scopes, worktree, reason, exit_condition, via_seat, request_id, temporary, created_at,
    created_by, retired_at, retired_by, retire_reason, pickup_claims, pickup_evidence,
    pickup_worktree, pickup_helper_results, pickup_owner";

const PRIVATE_COLUMNS: &str = "private_id, squad_id, platoon_id, reports_to, provider, model,
    effort, status, result_summary, created_at, reconciled_at";

struct RawUnit {
    unit_id: String,
    kind: String,
    parent_id: Option<String>,
    commander_seat: Option<String>,
    repo: Option<String>,
    provider: Option<String>,
    mode: Option<String>,
    scopes: String,
    worktree: Option<String>,
    reason: Option<String>,
    exit_condition: Option<String>,
    via_seat: Option<String>,
    request_id: Option<String>,
    temporary: i64,
    created_at: i64,
    created_by: Option<String>,
    retired_at: Option<i64>,
    retired_by: Option<String>,
    retire_reason: Option<String>,
    pickup_claims: Option<String>,
    pickup_evidence: String,
    pickup_worktree: Option<String>,
    pickup_helper_results: Option<String>,
    pickup_owner: Option<String>,
}

struct RawPrivate {
    private_id: String,
    squad_id: String,
    platoon_id: String,
    reports_to: String,
    provider: String,
    model: Option<String>,
    effort: Option<String>,
    status: String,
    result_summary: Option<String>,
    created_at: i64,
    reconciled_at: Option<i64>,
}

impl super::GroupTx<'_> {
    /// Change the unit, squad reinforcement route and direct reporting edge together.
    pub fn move_platoon(
        &self,
        platoon: &str,
        lieutenant: &str,
        parent: &str,
        receiver: &str,
    ) -> Result<(), Error> {
        let changed = self
            .conn
            .execute(
                "UPDATE group_unit SET parent_id=?3,via_seat=?4
            WHERE group_id=?1 AND unit_id=?2 AND retired_at IS NULL AND kind='platoon'
              AND commander_seat=?5",
                params![
                    self.group_id().as_str(),
                    platoon,
                    parent,
                    receiver,
                    lieutenant
                ],
            )
            .map_err(error::sql)?;
        let routed = self
            .conn
            .execute(
                "UPDATE group_roster_seat SET reports_to=?3
             WHERE group_id=?1 AND name=?2 AND role='lieutenant'",
                params![self.group_id().as_str(), lieutenant, receiver],
            )
            .map_err(error::sql)?;
        if changed != 1 || routed != 1 {
            return Err(Failure::GroupState("platoon or lieutenant no longer active").into());
        }
        self.conn
            .execute(
                "UPDATE group_unit SET via_seat=?3
             WHERE group_id=?1 AND parent_id=?2 AND kind='squad' AND retired_at IS NULL",
                params![self.group_id().as_str(), platoon, receiver],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Transfer command of an active platoon from `old_commander` to `new_commander`, align
    /// `new_commander`'s `reports_to` edge with `parent_commander`, and reparent any active,
    /// non-retired child squad commanders currently reporting to `old_commander`.
    pub fn transfer_platoon_command(
        &self,
        platoon: &str,
        old_commander: &str,
        new_commander: &str,
        parent_commander: &str,
    ) -> Result<Vec<String>, Error> {
        let changed = self
            .conn
            .execute(
                "UPDATE group_unit SET commander_seat = ?4
                  WHERE group_id = ?1 AND unit_id = ?2 AND retired_at IS NULL
                    AND kind = 'platoon' AND commander_seat = ?3",
                params![
                    self.group_id().as_str(),
                    platoon,
                    old_commander,
                    new_commander,
                ],
            )
            .map_err(error::sql)?;
        let routed = self
            .conn
            .execute(
                "UPDATE group_roster_seat SET reports_to = ?3
                  WHERE group_id = ?1 AND name = ?2 AND role = 'lieutenant'",
                params![self.group_id().as_str(), new_commander, parent_commander],
            )
            .map_err(error::sql)?;
        if changed != 1 || routed != 1 {
            return Err(Failure::GroupState("platoon command assignment changed").into());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT r.name FROM group_roster_seat AS r
                  WHERE r.group_id = ?1
                    AND r.reports_to = ?3
                    AND r.name IN (
                        SELECT commander_seat FROM group_unit
                         WHERE group_id = ?1 AND parent_id = ?2
                           AND kind = 'squad' AND retired_at IS NULL
                           AND commander_seat IS NOT NULL
                    )
                    AND NOT EXISTS (
                        SELECT 1 FROM group_seat AS s
                         WHERE s.group_id = r.group_id
                           AND s.name = r.name
                           AND s.retired_at IS NOT NULL
                    )
                  ORDER BY r.name ASC",
            )
            .map_err(error::sql)?;
        let reparented = stmt
            .query_map(
                params![self.group_id().as_str(), platoon, old_commander],
                |row| row.get::<_, String>(0),
            )
            .map_err(error::sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error::sql)?;
        drop(stmt);
        for seat in &reparented {
            self.conn
                .execute(
                    "UPDATE group_roster_seat SET reports_to = ?3
                      WHERE group_id = ?1 AND name = ?2 AND reports_to = ?4",
                    params![self.group_id().as_str(), seat, new_commander, old_commander],
                )
                .map_err(error::sql)?;
        }
        Ok(reparented)
    }
}

pub(super) fn list_units(
    conn: &Connection,
    group_id: &GroupId,
) -> Result<Vec<GroupUnitRecord>, Error> {
    let query = format!(
        "SELECT {UNIT_COLUMNS} FROM group_unit WHERE group_id = ?1 ORDER BY created_at ASC, unit_id ASC"
    );
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let rows = stmt
        .query_map([group_id.as_str()], decode_raw_unit)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter()
        .map(|raw| validate_raw_unit(group_id, raw))
        .collect()
}

pub(super) fn get_unit(
    conn: &Connection,
    group_id: &GroupId,
    unit_id: &str,
) -> Result<Option<GroupUnitRecord>, Error> {
    let query =
        format!("SELECT {UNIT_COLUMNS} FROM group_unit WHERE group_id = ?1 AND unit_id = ?2");
    let raw = conn
        .query_row(&query, params![group_id.as_str(), unit_id], decode_raw_unit)
        .optional()
        .map_err(error::sql)?;
    raw.map(|row| validate_raw_unit(group_id, row)).transpose()
}

pub(super) fn get_unit_by_request_id(
    conn: &Connection,
    group_id: &GroupId,
    request_id: &str,
) -> Result<Option<GroupUnitRecord>, Error> {
    let query =
        format!("SELECT {UNIT_COLUMNS} FROM group_unit WHERE group_id = ?1 AND request_id = ?2");
    let raw = conn
        .query_row(
            &query,
            params![group_id.as_str(), request_id],
            decode_raw_unit,
        )
        .optional()
        .map_err(error::sql)?;
    raw.map(|row| validate_raw_unit(group_id, row)).transpose()
}

pub(super) fn list_privates(
    conn: &Connection,
    group_id: &GroupId,
    squad_id: Option<&str>,
) -> Result<Vec<GroupUnitPrivateRecord>, Error> {
    let rows = match squad_id {
        Some(squad) => {
            let query = format!(
                "SELECT {PRIVATE_COLUMNS} FROM group_unit_private
                  WHERE group_id = ?1 AND squad_id = ?2
                  ORDER BY created_at ASC, private_id ASC"
            );
            let mut stmt = conn.prepare(&query).map_err(error::sql)?;
            stmt.query_map(params![group_id.as_str(), squad], decode_raw_private)
                .map_err(error::sql)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(error::sql)?
        }
        None => {
            let query = format!(
                "SELECT {PRIVATE_COLUMNS} FROM group_unit_private
                  WHERE group_id = ?1
                  ORDER BY squad_id ASC, created_at ASC, private_id ASC"
            );
            let mut stmt = conn.prepare(&query).map_err(error::sql)?;
            stmt.query_map([group_id.as_str()], decode_raw_private)
                .map_err(error::sql)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(error::sql)?
        }
    };
    rows.into_iter()
        .map(|raw| validate_raw_private(group_id, raw))
        .collect()
}

pub(super) fn insert_unit(
    conn: &Connection,
    group_id: &GroupId,
    unit: &NewGroupUnit<'_>,
) -> Result<(), Error> {
    let scopes_json = serde_json::to_string(unit.scopes).map_err(error::group_encode)?;
    conn.execute(
        "INSERT INTO group_unit(
            group_id, unit_id, kind, parent_id, commander_seat, repo, provider, mode,
            scopes, worktree, reason, exit_condition, via_seat, request_id, temporary,
            created_at, created_by
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, ?12, ?13, ?14, ?15,
            ?16, ?17
         )",
        params![
            group_id.as_str(),
            unit.unit_id,
            unit.kind.as_str(),
            unit.parent_id,
            unit.commander_seat,
            unit.repo,
            unit.provider,
            unit.mode.map(|mode| mode.as_str()),
            scopes_json,
            unit.worktree,
            unit.reason,
            unit.exit_condition,
            unit.via_seat,
            unit.request_id,
            i64::from(unit.temporary),
            unit.created_at,
            unit.created_by,
        ],
    )
    .map_err(error::sql)?;
    Ok(())
}

pub(super) fn insert_private(
    conn: &Connection,
    group_id: &GroupId,
    helper: &NewGroupUnitPrivate<'_>,
) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO group_unit_private(
            group_id, private_id, squad_id, platoon_id, reports_to, provider,
            model, effort, status, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'active', ?9)",
        params![
            group_id.as_str(),
            helper.private_id,
            helper.squad_id,
            helper.platoon_id,
            helper.reports_to,
            helper.provider,
            helper.model,
            helper.effort,
            helper.created_at,
        ],
    )
    .map_err(error::sql)?;
    Ok(())
}

pub(super) fn update_unit(
    conn: &Connection,
    group_id: &GroupId,
    unit: &UpdateGroupUnit<'_>,
) -> Result<bool, Error> {
    let changed = conn
        .execute(
            "UPDATE group_unit
                SET kind = ?3,
                    parent_id = ?4,
                    commander_seat = ?5,
                    repo = ?6,
                    provider = ?7,
                    mode = ?8
              WHERE group_id = ?1 AND unit_id = ?2 AND retired_at IS NULL",
            params![
                group_id.as_str(),
                unit.unit_id,
                unit.kind.as_str(),
                unit.parent_id,
                unit.commander_seat,
                unit.repo,
                unit.provider,
                unit.mode.map(|mode| mode.as_str()),
            ],
        )
        .map_err(error::sql)?;
    Ok(changed > 0)
}

pub(super) fn delete_planned_unit(
    conn: &Connection,
    group_id: &GroupId,
    unit_id: &str,
) -> Result<bool, Error> {
    let changed = conn
        .execute(
            "DELETE FROM group_unit
              WHERE group_id = ?1 AND unit_id = ?2 AND retired_at IS NULL
                AND NOT EXISTS (
                    SELECT 1 FROM group_unit child
                     WHERE child.group_id = group_unit.group_id
                       AND child.parent_id = group_unit.unit_id
                )
                AND NOT EXISTS (
                    SELECT 1 FROM group_unit_private p
                     WHERE p.group_id = group_unit.group_id
                       AND p.squad_id = group_unit.unit_id
                )
                AND (
                    commander_seat IS NULL
                    OR NOT EXISTS (
                        SELECT 1 FROM group_seat s
                         WHERE s.group_id = group_unit.group_id
                           AND s.name = group_unit.commander_seat
                    )
                )",
            params![group_id.as_str(), unit_id],
        )
        .map_err(error::sql)?;
    Ok(changed > 0)
}

pub(super) fn update_private(
    conn: &Connection,
    group_id: &GroupId,
    helper: &UpdateGroupUnitPrivate<'_>,
) -> Result<bool, Error> {
    let changed = conn
        .execute(
            "UPDATE group_unit_private
                SET squad_id = ?3,
                    platoon_id = ?4,
                    reports_to = ?5,
                    provider = ?6,
                    model = ?7,
                    effort = ?8
              WHERE group_id = ?1 AND private_id = ?2 AND status = 'active'",
            params![
                group_id.as_str(),
                helper.private_id,
                helper.squad_id,
                helper.platoon_id,
                helper.reports_to,
                helper.provider,
                helper.model,
                helper.effort,
            ],
        )
        .map_err(error::sql)?;
    Ok(changed > 0)
}

pub(super) fn delete_active_private(
    conn: &Connection,
    group_id: &GroupId,
    private_id: &str,
) -> Result<bool, Error> {
    let changed = conn
        .execute(
            "DELETE FROM group_unit_private
              WHERE group_id = ?1 AND private_id = ?2 AND status = 'active'",
            params![group_id.as_str(), private_id],
        )
        .map_err(error::sql)?;
    Ok(changed > 0)
}

pub(super) fn retire_unit(
    conn: &Connection,
    group_id: &GroupId,
    retire: &RetireGroupUnit<'_>,
) -> Result<Vec<String>, Error> {
    let evidence_json =
        serde_json::to_string(retire.pickup_evidence).map_err(error::group_encode)?;
    let changed = conn
        .execute(
            "UPDATE group_unit
                SET retired_at = ?3,
                    retired_by = ?4,
                    retire_reason = ?5,
                    pickup_claims = ?6,
                    pickup_evidence = ?7,
                    pickup_worktree = ?8,
                    pickup_helper_results = ?9,
                    pickup_owner = ?10
              WHERE group_id = ?1 AND unit_id = ?2 AND retired_at IS NULL",
            params![
                group_id.as_str(),
                retire.unit_id,
                retire.retired_at,
                retire.retired_by,
                retire.retire_reason,
                retire.pickup_claims,
                evidence_json,
                retire.pickup_worktree,
                retire.pickup_helper_results,
                retire.pickup_owner,
            ],
        )
        .map_err(error::sql)?;
    if changed == 0 {
        return Err(Failure::GroupState("unit is missing or already retired").into());
    }
    let active_privates: Vec<String> = list_privates(conn, group_id, Some(retire.unit_id))?
        .into_iter()
        .filter(|helper| helper.status == PrivateStatus::Active)
        .map(|helper| helper.private_id)
        .collect();
    if !active_privates.is_empty() {
        conn.execute(
            "UPDATE group_unit_private
                SET status = 'reconciled',
                    result_summary = ?3,
                    reconciled_at = ?4
              WHERE group_id = ?1 AND squad_id = ?2 AND status = 'active'",
            params![
                group_id.as_str(),
                retire.unit_id,
                retire.pickup_helper_results,
                retire.retired_at,
            ],
        )
        .map_err(error::sql)?;
    }
    Ok(active_privates)
}

fn decode_raw_unit(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawUnit> {
    Ok(RawUnit {
        unit_id: row.get(0)?,
        kind: row.get(1)?,
        parent_id: row.get(2)?,
        commander_seat: row.get(3)?,
        repo: row.get(4)?,
        provider: row.get(5)?,
        mode: row.get(6)?,
        scopes: row.get(7)?,
        worktree: row.get(8)?,
        reason: row.get(9)?,
        exit_condition: row.get(10)?,
        via_seat: row.get(11)?,
        request_id: row.get(12)?,
        temporary: row.get(13)?,
        created_at: row.get(14)?,
        created_by: row.get(15)?,
        retired_at: row.get(16)?,
        retired_by: row.get(17)?,
        retire_reason: row.get(18)?,
        pickup_claims: row.get(19)?,
        pickup_evidence: row.get(20)?,
        pickup_worktree: row.get(21)?,
        pickup_helper_results: row.get(22)?,
        pickup_owner: row.get(23)?,
    })
}

fn validate_raw_unit(group_id: &GroupId, raw: RawUnit) -> Result<GroupUnitRecord, Error> {
    let corrupt = |what: String| -> Error { Failure::HomeCorrupt(what).into() };
    let kind = UnitKind::from_wire(&raw.kind)
        .ok_or_else(|| corrupt(format!("invalid stored unit kind: {}", raw.kind)))?;
    let mode = raw
        .mode
        .map(|value| {
            PlatoonMode::from_wire(&value)
                .ok_or_else(|| corrupt(format!("invalid stored platoon mode: {value}")))
        })
        .transpose()?;
    let scopes: Vec<String> = serde_json::from_str(&raw.scopes)
        .map_err(|_| corrupt(format!("invalid stored unit scopes for {}", raw.unit_id)))?;
    let pickup_evidence: Vec<String> =
        serde_json::from_str(&raw.pickup_evidence).map_err(|_| {
            corrupt(format!(
                "invalid stored unit pickup_evidence for {}",
                raw.unit_id
            ))
        })?;
    Ok(GroupUnitRecord {
        group_id: group_id.clone(),
        unit_id: raw.unit_id,
        kind,
        parent_id: raw.parent_id,
        commander_seat: raw.commander_seat,
        repo: raw.repo,
        provider: raw.provider,
        mode,
        scopes,
        worktree: raw.worktree,
        reason: raw.reason,
        exit_condition: raw.exit_condition,
        via_seat: raw.via_seat,
        request_id: raw.request_id,
        temporary: raw.temporary != 0,
        created_at: raw.created_at,
        created_by: raw.created_by,
        retired_at: raw.retired_at,
        retired_by: raw.retired_by,
        retire_reason: raw.retire_reason,
        pickup_claims: raw.pickup_claims,
        pickup_evidence,
        pickup_worktree: raw.pickup_worktree,
        pickup_helper_results: raw.pickup_helper_results,
        pickup_owner: raw.pickup_owner,
    })
}

fn decode_raw_private(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawPrivate> {
    Ok(RawPrivate {
        private_id: row.get(0)?,
        squad_id: row.get(1)?,
        platoon_id: row.get(2)?,
        reports_to: row.get(3)?,
        provider: row.get(4)?,
        model: row.get(5)?,
        effort: row.get(6)?,
        status: row.get(7)?,
        result_summary: row.get(8)?,
        created_at: row.get(9)?,
        reconciled_at: row.get(10)?,
    })
}

fn validate_raw_private(
    group_id: &GroupId,
    raw: RawPrivate,
) -> Result<GroupUnitPrivateRecord, Error> {
    let status = PrivateStatus::from_wire(&raw.status).ok_or_else(|| {
        Failure::HomeCorrupt(format!("invalid stored private status: {}", raw.status))
    })?;
    Ok(GroupUnitPrivateRecord {
        group_id: group_id.clone(),
        private_id: raw.private_id,
        squad_id: raw.squad_id,
        platoon_id: raw.platoon_id,
        reports_to: raw.reports_to,
        provider: raw.provider,
        model: raw.model,
        effort: raw.effort,
        status,
        result_summary: raw.result_summary,
        created_at: raw.created_at,
        reconciled_at: raw.reconciled_at,
    })
}
