//! Group-scoped staffing records: the pinned `duty.toml` snapshot, the current plan and planned
//! host starts.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};

use super::seat::{self, generation_to_sql};
use crate::contract::{
    BeginSeatStart, ConfirmSeatStart, GroupId, GroupPlanRecord, NewSeatStart, OpeningAttempt,
    PinnedDuty, SeatBindResult, SeatStart, SeatStartState, SessionId, StageOpening, TitleState,
};
use crate::error;
use crate::error::Failure;
use crate::repository::group;

const START_COLUMNS: &str = "seat, state, action, planned_revision, updated_at, token,
    expected_generation, replacing, session_id, host_provider, host_model, host_effort,
    generation, headless, reason, title, title_state";

const PRE_REPLACE_START_COLUMNS: &str = "seat, state, action, planned_revision, updated_at, token,
    expected_generation,
    CASE
        WHEN state = 'starting' AND token IS NOT NULL AND expected_generation > 0 THEN 1
        ELSE 0
    END,
    session_id, host_provider, host_model, host_effort, generation, headless,
    CASE
        WHEN state = 'starting' AND token IS NOT NULL AND expected_generation > 0
            THEN COALESCE(reason, 'replacement_intent_unknown')
        ELSE reason
    END,
    title, title_state";

const UNMARKED_START_COLUMNS: &str = "seat, state, action, planned_revision, updated_at, token,
    expected_generation,
    CASE WHEN replacing = 0 AND state = 'starting' AND token IS NOT NULL
            AND expected_generation > 0 AND EXISTS (
                SELECT 1 FROM group_seat
                 WHERE group_seat.group_id = group_seat_start.group_id
                   AND group_seat.name = group_seat_start.seat
                   AND group_seat.session_id IS NOT NULL
                   AND group_seat.generation = group_seat_start.expected_generation)
        THEN 1 ELSE replacing
    END,
    session_id, host_provider, host_model, host_effort, generation, headless,
    CASE WHEN replacing = 0 AND state = 'starting' AND token IS NOT NULL
            AND expected_generation > 0 AND EXISTS (
                SELECT 1 FROM group_seat
                 WHERE group_seat.group_id = group_seat_start.group_id
                   AND group_seat.name = group_seat_start.seat
                   AND group_seat.session_id IS NOT NULL
                   AND group_seat.generation = group_seat_start.expected_generation)
        THEN COALESCE(reason, 'replacement_intent_unknown') ELSE reason
    END,
    title, title_state";

const LEGACY_START_COLUMNS: &str = "seat, state, action, planned_revision, updated_at, NULL,
    NULL, 0, NULL, NULL, NULL, NULL, NULL, 0, NULL, NULL, NULL";

struct RawStart {
    seat: String,
    state: String,
    action: String,
    planned_revision: i64,
    updated_at: i64,
    token: Option<String>,
    expected_generation: Option<i64>,
    replacing: i64,
    session_id: Option<String>,
    host_provider: Option<String>,
    host_model: Option<String>,
    host_effort: Option<String>,
    generation: Option<i64>,
    headless: i64,
    reason: Option<String>,
    title: Option<String>,
    title_state: Option<String>,
}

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

pub(super) fn seat_starts(
    conn: &Connection,
    group_id: &GroupId,
    has_pickup: bool,
    has_pickup_replace: bool,
    has_pickup_intent: bool,
) -> Result<Vec<SeatStart>, Error> {
    let columns = if !has_pickup {
        LEGACY_START_COLUMNS
    } else if !has_pickup_replace {
        PRE_REPLACE_START_COLUMNS
    } else if !has_pickup_intent {
        UNMARKED_START_COLUMNS
    } else {
        START_COLUMNS
    };
    let query =
        format!("SELECT {columns} FROM group_seat_start WHERE group_id = ?1 ORDER BY seat ASC");
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let rows = stmt
        .query_map([group_id.as_str()], decode_raw_start)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter().map(validate_raw_start).collect()
}

/// Read one seat's start inside a write transaction.
pub(super) fn seat_start(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
) -> Result<Option<SeatStart>, Error> {
    let query =
        format!("SELECT {START_COLUMNS} FROM group_seat_start WHERE group_id = ?1 AND seat = ?2");
    let raw = conn
        .query_row(&query, params![group_id.as_str(), seat], decode_raw_start)
        .optional()
        .map_err(error::sql)?;
    raw.map(validate_raw_start).transpose()
}

fn decode_raw_start(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawStart> {
    Ok(RawStart {
        seat: row.get(0)?,
        state: row.get(1)?,
        action: row.get(2)?,
        planned_revision: row.get(3)?,
        updated_at: row.get(4)?,
        token: row.get(5)?,
        expected_generation: row.get(6)?,
        replacing: row.get(7)?,
        session_id: row.get(8)?,
        host_provider: row.get(9)?,
        host_model: row.get(10)?,
        host_effort: row.get(11)?,
        generation: row.get(12)?,
        headless: row.get(13)?,
        reason: row.get(14)?,
        title: row.get(15)?,
        title_state: row.get(16)?,
    })
}

fn validate_raw_start(raw: RawStart) -> Result<SeatStart, Error> {
    let corrupt = |what: String| -> Error { Failure::HomeCorrupt(what).into() };
    let state = SeatStartState::from_wire(&raw.state)
        .ok_or_else(|| corrupt(format!("invalid stored seat start state: {}", raw.state)))?;
    let planned_revision = u64::try_from(raw.planned_revision).map_err(|_| {
        corrupt(format!(
            "invalid stored start revision {}",
            raw.planned_revision
        ))
    })?;
    let expected_generation = raw
        .expected_generation
        .map(u64::try_from)
        .transpose()
        .map_err(|_| corrupt("invalid stored start expected_generation".to_owned()))?;
    let generation = raw
        .generation
        .map(u64::try_from)
        .transpose()
        .map_err(|_| corrupt("invalid stored start generation".to_owned()))?;
    let session_id = raw
        .session_id
        .map(SessionId::try_new)
        .transpose()
        .map_err(|_| corrupt("invalid stored start session_id".to_owned()))?;
    let title_state = raw
        .title_state
        .map(|value| {
            TitleState::from_wire(&value)
                .ok_or_else(|| corrupt(format!("invalid stored title state: {value}")))
        })
        .transpose()?;
    Ok(SeatStart {
        seat: raw.seat,
        state,
        action: raw.action,
        planned_revision,
        updated_at: raw.updated_at,
        token: raw.token,
        expected_generation,
        replacing: raw.replacing != 0,
        session_id,
        host_provider: raw.host_provider,
        host_model: raw.host_model,
        host_effort: raw.host_effort,
        generation,
        headless: raw.headless != 0,
        reason: raw.reason,
        title: raw.title,
        title_state,
    })
}

/// Persist a host request on one seat's start before the host is invoked.
///
/// A planned or failed start takes the new token. An uncertain (`starting`) start takes it only
/// from a caller that names its token in `supersedes`: a compare-and-set against the request the
/// caller reconciled, so a caller that read an older start is refused. A verified online start
/// takes it only for a replacement, and its verified identity stays until a successor is
/// confirmed. Replacement intent is stored on the start row until the request settles.
pub(super) fn begin_start(
    conn: &Connection,
    group_id: &GroupId,
    begin: &BeginSeatStart<'_>,
) -> Result<SeatStart, Error> {
    let seat = seat::load_seat(conn, group_id, begin.seat)?;
    if seat.as_ref().is_some_and(|seat| seat.retired_at.is_some()) {
        return Err(Failure::SeatRetired(begin.seat.to_owned()).into());
    }
    let current =
        seat_start(conn, group_id, begin.seat)?.ok_or_else(|| Failure::StaleSeatStart {
            seat: begin.seat.to_owned(),
            reason: "the seat has no planned start",
        })?;
    if current.state == SeatStartState::Online && !begin.replace {
        let verified_online = seat.is_some_and(|seat| {
            seat.session_id.is_some()
                && seat.session_id == current.session_id
                && current.generation == Some(seat.generation)
        });
        if verified_online {
            return Err(Failure::StaleSeatStart {
                seat: begin.seat.to_owned(),
                reason: "the seat is already online",
            }
            .into());
        }
    }
    // Every request this build begins carries a token; a tokenless `starting` row predates
    // tokens and names no request that could still be in flight.
    let pending = if current.state == SeatStartState::Starting {
        current.token.as_deref()
    } else {
        None
    };
    if pending != begin.supersedes {
        return Err(Failure::StaleSeatStart {
            seat: begin.seat.to_owned(),
            reason: if pending.is_some() {
                "another host request is in flight"
            } else {
                "the superseded host request has already settled"
            },
        }
        .into());
    }
    conn.execute(
        "UPDATE group_seat_start
            SET state = 'starting', token = ?3, expected_generation = ?4, replacing = ?5,
                expected_assignment_rev = assignment_rev, reason = NULL, updated_at = ?6
          WHERE group_id = ?1 AND seat = ?2",
        params![
            group_id.as_str(),
            begin.seat,
            begin.token,
            generation_to_sql(begin.expected_generation)?,
            i64::from(begin.replace),
            begin.at
        ],
    )
    .map_err(error::sql)?;
    seat_start(conn, group_id, begin.seat)?.ok_or_else(|| {
        Failure::HomeCorrupt(format!("missing seat start {} after update", begin.seat)).into()
    })
}

fn check_assignment_rev(conn: &Connection, group_id: &GroupId, seat: &str) -> Result<bool, Error> {
    let raw: Option<(i64, Option<i64>)> = conn
        .query_row(
            "SELECT assignment_rev, expected_assignment_rev
               FROM group_seat_start
              WHERE group_id = ?1 AND seat = ?2",
            params![group_id.as_str(), seat],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error::sql)?;
    let Some((assignment_rev, expected_assignment_rev)) = raw else {
        return Ok(false);
    };
    let current = u64::try_from(assignment_rev)
        .map_err(|_| Failure::HomeCorrupt("invalid stored start assignment_rev".to_owned()))?;
    let expected = expected_assignment_rev
        .map(u64::try_from)
        .transpose()
        .map_err(|_| {
            Failure::HomeCorrupt("invalid stored start expected_assignment_rev".to_owned())
        })?
        .unwrap_or(0);
    Ok(current == expected)
}

/// Whether the seat's start still holds the assignment revision recorded when it began.
pub(super) fn seat_start_assignment_current(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
) -> Result<bool, Error> {
    check_assignment_rev(conn, group_id, seat)
}

/// Bind a verified host session to a starting seat and mark the start online, together.
///
/// The start must still carry `confirm.token`, match the assignment revision recorded when the
/// request began, and the seat must still hold the occupant generation the request expected;
/// otherwise the confirmation is stale and changes nothing. The session may hold no other seat.
/// The seat binding, indexed session route, occupant generation, seat history and the start's
/// verified identity commit in the caller's transaction.
pub(super) fn confirm_start(
    conn: &Connection,
    group_id: &GroupId,
    confirm: &ConfirmSeatStart<'_>,
) -> Result<SeatBindResult, Error> {
    let stale = |reason: &'static str| -> Error {
        Failure::StaleSeatStart {
            seat: confirm.seat.to_owned(),
            reason,
        }
        .into()
    };
    let start = seat_start(conn, group_id, confirm.seat)?
        .ok_or_else(|| stale("the seat has no planned start"))?;
    if start.state != SeatStartState::Starting || start.token.as_deref() != Some(confirm.token) {
        return Err(stale(
            "a newer host request or confirmation superseded this one",
        ));
    }
    if !check_assignment_rev(conn, group_id, confirm.seat)? {
        return Err(stale("the seat assignment changed after the host request"));
    }
    let expected = start.expected_generation.unwrap_or(0);
    let seat = seat::load_seat(conn, group_id, confirm.seat)?;
    let current = seat.as_ref().map_or(0, |seat| seat.generation);
    if current != expected {
        return Err(stale("the seat changed occupant after the host request"));
    }
    if seat.as_ref().is_some_and(|seat| seat.retired_at.is_some()) {
        return Err(Failure::SeatRetired(confirm.seat.to_owned()).into());
    }
    if start.replacing
        && seat
            .as_ref()
            .is_some_and(|seat| seat.session_id.as_ref() == Some(confirm.session))
    {
        return Err(Failure::ReplacementNotDistinct(confirm.seat.to_owned()).into());
    }
    let holder: Option<(String, String)> = conn
        .query_row(
            "SELECT group_id, seat FROM group_session_route WHERE session_id = ?1",
            [confirm.session.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error::sql)?;
    if let Some((holder_group, holder_seat)) = holder
        && (holder_group != group_id.as_str() || holder_seat != confirm.seat)
    {
        return Err(Failure::StartSessionConflict(
            "the reported session already holds another seat",
        )
        .into());
    }
    let expected_generation = (expected > 0).then_some(expected);
    let bound = seat::bind_seat(
        conn,
        group_id,
        confirm.seat,
        expected_generation,
        Some(confirm.session),
        None,
        confirm.at,
    )?;
    conn.execute(
        "UPDATE group_seat_start
            SET state = 'online', replacing = 0, session_id = ?3, host_provider = ?4,
                host_model = ?5, host_effort = ?6, generation = ?7, headless = ?8, reason = NULL,
                title = NULL, title_state = NULL, updated_at = ?9
          WHERE group_id = ?1 AND seat = ?2",
        params![
            group_id.as_str(),
            confirm.seat,
            confirm.session.as_str(),
            confirm.provider,
            confirm.model,
            confirm.effort,
            generation_to_sql(bound.seat.generation)?,
            i64::from(confirm.headless),
            confirm.at
        ],
    )
    .map_err(error::sql)?;
    Ok(bound)
}

/// Mark the starting request `token` failed with the operator action that completes it.
///
/// Returns `false` and changes nothing when a newer request superseded `token`.
pub(super) fn fail_start(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
    token: &str,
    action: &str,
    reason: &str,
    at: i64,
) -> Result<bool, Error> {
    let changed = conn
        .execute(
            "UPDATE group_seat_start
                SET state = 'failed', replacing = 0, action = ?4, reason = ?5, updated_at = ?6
              WHERE group_id = ?1 AND seat = ?2 AND state = 'starting' AND token = ?3",
            params![group_id.as_str(), seat, token, action, reason, at],
        )
        .map_err(error::sql)?;
    Ok(changed > 0)
}

/// Return the starting request `token` to a pending manual start carrying `action`.
///
/// Returns `false` and changes nothing when a newer request superseded `token`.
pub(super) fn release_start(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
    token: &str,
    action: &str,
    at: i64,
) -> Result<bool, Error> {
    let changed = conn
        .execute(
            "UPDATE group_seat_start
                SET state = 'planned', replacing = 0, action = ?4, reason = NULL, updated_at = ?5
              WHERE group_id = ?1 AND seat = ?2 AND state = 'starting' AND token = ?3",
            params![group_id.as_str(), seat, token, action, at],
        )
        .map_err(error::sql)?;
    Ok(changed > 0)
}

/// Record the chat-title outcome for the online occupant at `generation`.
///
/// Returns whether this is the occupant's first unavailable-rename notice; `false` for a rename,
/// a repeated notice or a superseded generation, which changes nothing.
pub(super) fn record_title(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
    generation: u64,
    title: &str,
    state: TitleState,
    at: i64,
) -> Result<bool, Error> {
    let Some(start) = seat_start(conn, group_id, seat)? else {
        return Ok(false);
    };
    if start.state != SeatStartState::Online || start.generation != Some(generation) {
        return Ok(false);
    }
    let first_notice =
        state == TitleState::Unavailable && start.title_state != Some(TitleState::Unavailable);
    conn.execute(
        "UPDATE group_seat_start SET title = ?3, title_state = ?4, updated_at = ?5
          WHERE group_id = ?1 AND seat = ?2",
        params![group_id.as_str(), seat, title, state.as_str(), at],
    )
    .map_err(error::sql)?;
    Ok(first_notice)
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

/// Forget the starts of removed `seats` that were never asked for. A start that a host was asked
/// for and that was released keeps its token, and its row stays as the only trace of it.
pub(super) fn drop_planned_starts(
    conn: &Connection,
    group_id: &GroupId,
    seats: &[String],
) -> Result<(), Error> {
    for seat in seats {
        conn.execute(
            "DELETE FROM group_seat_start
              WHERE group_id = ?1 AND seat = ?2 AND state = 'planned' AND token IS NULL",
            params![group_id.as_str(), seat],
        )
        .map_err(error::sql)?;
    }
    Ok(())
}

/// Bump `assignment_rev` for seats whose launch assignment changed or that left the plan.
///
/// Leaves `state`, `action`, `token` and `planned_revision` untouched so non-planned rows keep
/// their recorded request while any in-flight host confirmation fails closed.
pub(super) fn invalidate_start_assignments(
    conn: &Connection,
    group_id: &GroupId,
    seats: &[String],
) -> Result<(), Error> {
    for seat in seats {
        conn.execute(
            "UPDATE group_seat_start
                SET assignment_rev = assignment_rev + 1
              WHERE group_id = ?1 AND seat = ?2",
            params![group_id.as_str(), seat],
        )
        .map_err(error::sql)?;
    }
    Ok(())
}
