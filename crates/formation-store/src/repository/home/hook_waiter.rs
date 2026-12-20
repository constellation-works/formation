//! Group-scoped per-seat hook waiter leases with monotonic tokens and generation fencing.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use super::seat;
use crate::contract::{GroupId, SessionId};
use crate::error;

/// Hook waiter lease state visible in one group's committed snapshot.
pub struct GroupHookWaiterRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupHookWaiterRead<'_> {
    /// Whether `(seat, token)` still owns a live waiter lease for `session` at `now` in this group.
    pub fn holds_lease(
        &self,
        seat_name: &str,
        token: i64,
        session: &SessionId,
        now: i64,
    ) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        holds_lease(
            self.conn,
            self.group_id,
            seat_name,
            token,
            None,
            session,
            now,
        )
    }

    /// Whether `(seat, token)` still owns a live waiter lease at `expected_generation` for
    /// `session` at `now` in this group.
    pub fn holds_lease_for_generation(
        &self,
        seat_name: &str,
        token: i64,
        expected_generation: u64,
        session: &SessionId,
        now: i64,
    ) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        holds_lease(
            self.conn,
            self.group_id,
            seat_name,
            token,
            Some(expected_generation),
            session,
            now,
        )
    }
}

/// Group-scoped per-seat hook waiter lease mutations inside one write transaction.
pub struct GroupHookWaiter<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupHookWaiter<'_> {
    /// Claim the per-seat waiter lease in this group when `session` holds `seat` and no live
    /// waiter owns it.
    pub fn claim(
        &self,
        seat_name: &str,
        session: &SessionId,
        pid: u32,
        now: i64,
        expires_at: i64,
    ) -> Result<Option<i64>, Error> {
        let Some(current) = seat::load_seat(self.conn, self.group_id, seat_name)? else {
            return Ok(None);
        };
        if current.retired_at.is_some() || current.session_id.as_ref() != Some(session) {
            return Ok(None);
        }
        claim_at_generation(
            self.conn,
            self.group_id,
            seat_name,
            current.generation,
            session,
            pid,
            now,
            expires_at,
        )
    }

    /// Claim the per-seat waiter lease only when `(seat, expected_generation, session)` matches
    /// the live occupant in this group.
    pub fn claim_for_generation(
        &self,
        seat_name: &str,
        expected_generation: u64,
        session: &SessionId,
        pid: u32,
        now: i64,
        expires_at: i64,
    ) -> Result<Option<i64>, Error> {
        let current = seat::verify_occupant(
            self.conn,
            self.group_id,
            seat_name,
            expected_generation,
            session,
        )?;
        claim_at_generation(
            self.conn,
            self.group_id,
            seat_name,
            current.generation,
            session,
            pid,
            now,
            expires_at,
        )
    }

    /// Renew a live lease held by `(seat, token, session)` while seat binding and generation hold.
    pub fn renew(
        &self,
        seat_name: &str,
        token: i64,
        session: &SessionId,
        now: i64,
        expires_at: i64,
    ) -> Result<bool, Error> {
        renew_lease(
            self.conn,
            self.group_id,
            seat_name,
            token,
            None,
            session,
            now,
            expires_at,
        )
    }

    /// Renew a live lease only when the seat is still at `expected_generation`.
    pub fn renew_for_generation(
        &self,
        seat_name: &str,
        token: i64,
        expected_generation: u64,
        session: &SessionId,
        now: i64,
        expires_at: i64,
    ) -> Result<bool, Error> {
        renew_lease(
            self.conn,
            self.group_id,
            seat_name,
            token,
            Some(expected_generation),
            session,
            now,
            expires_at,
        )
    }

    /// Check the lease inside a write transaction before committing delivery.
    pub fn holds_lease(
        &self,
        seat_name: &str,
        token: i64,
        session: &SessionId,
        now: i64,
    ) -> Result<bool, Error> {
        holds_lease(
            self.conn,
            self.group_id,
            seat_name,
            token,
            None,
            session,
            now,
        )
    }

    /// Check the lease and occupant generation inside a write transaction before committing.
    pub fn holds_lease_for_generation(
        &self,
        seat_name: &str,
        token: i64,
        expected_generation: u64,
        session: &SessionId,
        now: i64,
    ) -> Result<bool, Error> {
        holds_lease(
            self.conn,
            self.group_id,
            seat_name,
            token,
            Some(expected_generation),
            session,
            now,
        )
    }

    /// Release only the lease matching `(group_id, seat, token)`, keeping `token` monotonic.
    pub fn release(&self, seat_name: &str, token: i64) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE group_hook_waiter
                    SET generation = NULL, session_id = NULL, pid = NULL,
                        heartbeat = NULL, expires_at = NULL
                  WHERE group_id = ?1 AND seat = ?2 AND token = ?3
                    AND session_id IS NOT NULL",
                params![self.group_id.as_str(), seat_name, token],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }
}

#[allow(clippy::too_many_arguments)]
fn claim_at_generation(
    conn: &Connection,
    group_id: &GroupId,
    seat_name: &str,
    generation: u64,
    session: &SessionId,
    pid: u32,
    now: i64,
    expires_at: i64,
) -> Result<Option<i64>, Error> {
    let gen_sql = seat::generation_to_sql(generation)?;
    conn.query_row(
        "INSERT INTO group_hook_waiter (
            group_id, seat, token, generation, session_id, pid, heartbeat, expires_at
         ) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(group_id, seat) DO UPDATE SET
            token = group_hook_waiter.token + 1,
            generation = excluded.generation,
            session_id = excluded.session_id,
            pid = excluded.pid,
            heartbeat = excluded.heartbeat,
            expires_at = excluded.expires_at
         WHERE group_hook_waiter.session_id IS NULL
            OR group_hook_waiter.expires_at <= excluded.heartbeat
            OR group_hook_waiter.session_id != excluded.session_id
            OR group_hook_waiter.generation != excluded.generation
         RETURNING token",
        params![
            group_id.as_str(),
            seat_name,
            gen_sql,
            session.as_str(),
            i64::from(pid),
            now,
            expires_at,
        ],
        |row| row.get(0),
    )
    .optional()
    .map_err(error::sql)
}

#[allow(clippy::too_many_arguments)]
fn renew_lease(
    conn: &Connection,
    group_id: &GroupId,
    seat_name: &str,
    token: i64,
    expected_generation: Option<u64>,
    session: &SessionId,
    now: i64,
    expires_at: i64,
) -> Result<bool, Error> {
    let expected_sql = expected_generation
        .map(seat::generation_to_sql)
        .transpose()?;
    conn.execute(
        "UPDATE group_hook_waiter
            SET heartbeat = ?5, expires_at = ?6
          WHERE group_id = ?1
            AND seat = ?2
            AND token = ?3
            AND session_id = ?4
            AND expires_at > ?5
            AND (?7 IS NULL OR generation = ?7)
            AND EXISTS (
                SELECT 1
                  FROM group_seat AS s
                  JOIN group_record AS g ON g.group_id = s.group_id
                 WHERE s.group_id = ?1
                   AND s.name = ?2
                   AND s.session_id = ?4
                   AND s.generation = group_hook_waiter.generation
                   AND s.retired_at IS NULL
                   AND g.lifecycle != 'closed'
            )",
        params![
            group_id.as_str(),
            seat_name,
            token,
            session.as_str(),
            now,
            expires_at,
            expected_sql,
        ],
    )
    .map(|affected| affected == 1)
    .map_err(error::sql)
}

fn holds_lease(
    conn: &Connection,
    group_id: &GroupId,
    seat_name: &str,
    token: i64,
    expected_generation: Option<u64>,
    session: &SessionId,
    now: i64,
) -> Result<bool, Error> {
    let expected_sql = expected_generation
        .map(seat::generation_to_sql)
        .transpose()?;
    conn.query_row(
        "SELECT EXISTS (
            SELECT 1
              FROM group_hook_waiter AS waiter
              JOIN group_seat AS s
                ON s.group_id = waiter.group_id AND s.name = waiter.seat
              JOIN group_record AS g
                ON g.group_id = s.group_id
             WHERE waiter.group_id = ?1
               AND waiter.seat = ?2
               AND waiter.token = ?3
               AND waiter.session_id = ?4
               AND s.session_id = ?4
               AND waiter.generation = s.generation
               AND (?6 IS NULL OR waiter.generation = ?6)
               AND s.retired_at IS NULL
               AND g.lifecycle != 'closed'
               AND waiter.expires_at > ?5
         )",
        params![
            group_id.as_str(),
            seat_name,
            token,
            session.as_str(),
            now,
            expected_sql,
        ],
        |row| row.get(0),
    )
    .map_err(error::sql)
}
