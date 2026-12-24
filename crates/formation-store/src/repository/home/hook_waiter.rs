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
    pub(crate) has_session_routing: bool,
}

impl GroupHookWaiterRead<'_> {
    /// Whether a hook waiter still has a live registration in this group.
    pub fn has_live_waiter(&self, now: i64) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM group_hook_waiter
                    WHERE group_id = ?1 AND expires_at > ?2 AND session_id IS NOT NULL)",
                params![self.group_id.as_str(), now],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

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
            self.has_session_routing,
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
            self.has_session_routing,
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
        if current.retired_at.is_some()
            || current.session_id.as_ref() != Some(session)
            || !seat::verify_session_route(
                self.conn,
                self.group_id,
                seat_name,
                current.generation,
                session,
                true,
                true,
            )?
        {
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
        if !seat::verify_session_route(
            self.conn,
            self.group_id,
            seat_name,
            current.generation,
            session,
            true,
            true,
        )? {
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
            true,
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
            true,
        )
    }

    /// Whether a live waiter holds this seat's mailbox at `now`.
    pub fn is_waiting(&self, seat_name: &str, now: i64) -> Result<bool, Error> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM group_hook_waiter AS w
                    JOIN group_seat AS s ON s.group_id = w.group_id AND s.name = w.seat
                    WHERE w.group_id = ?1 AND w.seat = ?2 AND w.expires_at > ?3
                      AND w.session_id = s.session_id AND w.generation = s.generation)",
                params![self.group_id.as_str(), seat_name, now],
                |row| row.get(0),
            )
            .map_err(error::sql)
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
                  FROM group_session_route AS r
                  JOIN group_seat AS s
                    ON s.group_id = r.group_id AND s.name = r.seat
                  JOIN group_record AS g ON g.group_id = s.group_id
                 WHERE r.session_id = ?4
                   AND r.group_id = ?1
                   AND r.seat = ?2
                   AND r.generation = group_hook_waiter.generation
                   AND s.session_id = r.session_id
                   AND s.generation = r.generation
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

#[allow(clippy::too_many_arguments)]
fn holds_lease(
    conn: &Connection,
    group_id: &GroupId,
    seat_name: &str,
    token: i64,
    expected_generation: Option<u64>,
    session: &SessionId,
    now: i64,
    has_session_routing: bool,
) -> Result<bool, Error> {
    let expected_sql = expected_generation
        .map(seat::generation_to_sql)
        .transpose()?;
    let query = if has_session_routing {
        "SELECT EXISTS (
            SELECT 1
              FROM group_hook_waiter AS waiter
              JOIN group_session_route AS r
                ON r.group_id = waiter.group_id
               AND r.seat = waiter.seat
               AND r.session_id = waiter.session_id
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
               AND r.generation = s.generation
               AND (?6 IS NULL OR waiter.generation = ?6)
               AND s.retired_at IS NULL
               AND g.lifecycle != 'closed'
               AND waiter.expires_at > ?5
         )"
    } else {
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
         )"
    };
    conn.query_row(
        query,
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
