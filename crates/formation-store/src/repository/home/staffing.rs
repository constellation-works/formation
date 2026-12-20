//! Group-scoped staffing records: the pinned `duty.toml` snapshot, the current plan and planned
//! host starts.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::{
    GroupId, GroupPlanRecord, NewSeatStart, OpeningAttempt, PinnedDuty, SeatStart, SeatStartState,
    StageOpening,
};
use crate::error;
use crate::error::Failure;
use crate::repository::group;

pub(super) fn pinned_duty(
    conn: &Connection,
    group_id: &GroupId,
) -> Result<Option<PinnedDuty>, Error> {
    conn.query_row(
        "SELECT source, digest, text, pinned_at FROM group_duty_snapshot WHERE group_id = ?1",
        [group_id.as_str()],
        |row| {
            Ok(PinnedDuty {
                group_id: group_id.clone(),
                source: row.get(0)?,
                digest: row.get(1)?,
                text: row.get(2)?,
                pinned_at: row.get(3)?,
            })
        },
    )
    .optional()
    .map_err(error::sql)
}

pub(super) fn plan(
    conn: &Connection,
    group_id: &GroupId,
) -> Result<Option<GroupPlanRecord>, Error> {
    let raw = conn
        .query_row(
            "SELECT attempt_id, opening_digest, digest, plan, revision
               FROM group_plan WHERE group_id = ?1",
            [group_id.as_str()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()
        .map_err(error::sql)?;
    let Some((attempt, opening_digest, digest, plan, revision)) = raw else {
        return Ok(None);
    };
    let attempt = OpeningAttempt::try_new(attempt)
        .map_err(|_| Failure::HomeCorrupt("invalid stored group_plan attempt_id".to_owned()))?;
    let revision = u64::try_from(revision)
        .map_err(|_| Failure::HomeCorrupt(format!("invalid stored plan revision {revision}")))?;
    Ok(Some(GroupPlanRecord {
        group_id: group_id.clone(),
        attempt,
        opening_digest,
        digest,
        plan,
        revision,
    }))
}

pub(super) fn seat_starts(conn: &Connection, group_id: &GroupId) -> Result<Vec<SeatStart>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT seat, state, action, planned_revision, updated_at
               FROM group_seat_start
              WHERE group_id = ?1
              ORDER BY seat ASC",
        )
        .map_err(error::sql)?;
    let rows = stmt
        .query_map([group_id.as_str()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter()
        .map(|(seat, state, action, planned_revision, updated_at)| {
            let state = SeatStartState::from_wire(&state).ok_or_else(|| {
                Failure::HomeCorrupt(format!("invalid stored seat start state: {state}"))
            })?;
            let planned_revision = u64::try_from(planned_revision).map_err(|_| {
                Failure::HomeCorrupt(format!("invalid stored start revision {planned_revision}"))
            })?;
            Ok(SeatStart {
                seat,
                state,
                action,
                planned_revision,
                updated_at,
            })
        })
        .collect()
}

pub(super) fn stage_opening(
    conn: &Connection,
    group_id: &GroupId,
    attempt: &OpeningAttempt,
    revision: u64,
    stage: &StageOpening<'_>,
) -> Result<(), Error> {
    if revision != 1 {
        return Err(
            Failure::GroupState("staffing is staged only with the opening revision").into(),
        );
    }
    if pinned_duty(conn, group_id)?.is_some() || plan(conn, group_id)?.is_some() {
        return Err(Failure::GroupState("group staffing is already staged").into());
    }
    conn.execute(
        "INSERT INTO group_duty_snapshot (group_id, source, digest, text, pinned_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            group_id.as_str(),
            stage.duty_source,
            stage.duty_digest,
            stage.duty_text,
            stage.at,
        ],
    )
    .map_err(error::sql)?;
    conn.execute(
        "INSERT INTO group_plan (group_id, attempt_id, opening_digest, digest, plan, revision)
         VALUES (?1, ?2, ?3, ?3, ?4, 1)",
        params![
            group_id.as_str(),
            attempt.as_str(),
            stage.plan_digest,
            stage.plan
        ],
    )
    .map_err(error::sql)?;
    plan_starts(conn, group_id, stage.starts, revision, stage.at)
}

pub(super) fn replace_plan(
    conn: &Connection,
    group_id: &GroupId,
    digest: &str,
    plan: &str,
    revision: u64,
) -> Result<(), Error> {
    let changed = conn
        .execute(
            "UPDATE group_plan SET digest = ?1, plan = ?2, revision = ?3 WHERE group_id = ?4",
            params![
                digest,
                plan,
                group::revision_to_sql(revision)?,
                group_id.as_str()
            ],
        )
        .map_err(error::sql)?;
    if changed == 0 {
        return Err(Failure::GroupState("group has no staffing plan").into());
    }
    Ok(())
}

pub(super) fn plan_starts(
    conn: &Connection,
    group_id: &GroupId,
    starts: &[NewSeatStart<'_>],
    revision: u64,
    at: i64,
) -> Result<(), Error> {
    let revision = group::revision_to_sql(revision)?;
    for start in starts {
        conn.execute(
            "INSERT INTO group_seat_start
                (group_id, seat, state, action, planned_revision, updated_at)
             VALUES (?1, ?2, 'planned', ?3, ?4, ?5)
             ON CONFLICT(group_id, seat) DO UPDATE
                SET action = excluded.action,
                    planned_revision = excluded.planned_revision,
                    updated_at = excluded.updated_at
              WHERE group_seat_start.state = 'planned'
                AND group_seat_start.action != excluded.action",
            params![group_id.as_str(), start.seat, start.action, revision, at],
        )
        .map_err(error::sql)?;
    }
    Ok(())
}

pub(super) fn drop_planned_starts(
    conn: &Connection,
    group_id: &GroupId,
    seats: &[String],
) -> Result<(), Error> {
    for seat in seats {
        conn.execute(
            "DELETE FROM group_seat_start
              WHERE group_id = ?1 AND seat = ?2 AND state = 'planned'",
            params![group_id.as_str(), seat],
        )
        .map_err(error::sql)?;
    }
    Ok(())
}
