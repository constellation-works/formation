//! Group-scoped seat bindings, occupant generations and hook wake state.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::contract::{
    ADMIRAL, GroupId, GroupSeatState, HookProvider, Mailbox, SeatBindResult, SeatHistoryEntry,
    SeatHistoryEvent, SessionId,
};
use crate::error;
use crate::error::Failure;

const SEAT_COLUMNS: &str = "group_id, name, generation, session_id, seen, hook_provider, \
    hook_busy, wake_requested, retired_at";

const HISTORY_COLUMNS: &str =
    "group_id, seat, generation, event, session_id, replaced_session_id, at";

/// Seat bindings visible in one group's committed snapshot.
pub struct GroupSeatsRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
    pub(crate) has_session_routing: bool,
    pub(crate) has_seat_prior_seen: bool,
}

impl GroupSeatsRead<'_> {
    /// Read one seat's full state and occupant generation in this group, if present.
    pub fn get(&self, name: &str) -> Result<Option<GroupSeatState>, Error> {
        if !self.available {
            return Ok(None);
        }
        load_seat(self.conn, self.group_id, name)
    }

    /// List every seat in this group in alphabetical name order.
    pub fn list(&self) -> Result<Vec<GroupSeatState>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let query =
            format!("SELECT {SEAT_COLUMNS} FROM group_seat WHERE group_id = ?1 ORDER BY name ASC");
        let mut stmt = self.conn.prepare(&query).map_err(error::sql)?;
        let rows = stmt
            .query_map([self.group_id.as_str()], decode_raw_seat)
            .map_err(error::sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error::sql)?;
        rows.into_iter().map(validate_raw_seat).collect()
    }

    /// Joined seats and their last presence in this group, without reading mailbox counts.
    pub fn presence(&self) -> Result<Vec<(String, i64)>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT name, seen FROM group_seat WHERE group_id = ?1 ORDER BY name ASC")
            .map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
    }

    /// Latest presence timestamp across current and prior occupants in this group, excluding
    /// `admiral`, or `None` when no seat has been seen.
    pub fn last_seen(&self) -> Result<Option<i64>, Error> {
        if !self.available {
            return Ok(None);
        }
        let current: Option<i64> = self
            .conn
            .query_row(
                "SELECT MAX(seen) FROM group_seat
                  WHERE group_id = ?1 AND name != ?2 AND seen > 0",
                params![self.group_id.as_str(), ADMIRAL],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        let prior: Option<i64> = if self.has_seat_prior_seen {
            self.conn
                .query_row(
                    "SELECT MAX(prior_seen) FROM group_seat_history
                      WHERE group_id = ?1 AND seat != ?2 AND prior_seen > 0",
                    params![self.group_id.as_str(), ADMIRAL],
                    |row| row.get(0),
                )
                .map_err(error::sql)?
        } else {
            None
        };
        Ok(current.into_iter().chain(prior).max())
    }

    /// Whether a seat with this name exists in this group.
    pub fn contains(&self, name: &str) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        self.conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM group_seat WHERE group_id = ?1 AND name = ?2)",
                params![self.group_id.as_str(), name],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// Whether an active (non-retired) seat with this name exists in this group.
    pub fn contains_active(&self, name: &str) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        self.conn
            .query_row(
                "SELECT EXISTS (
                    SELECT 1 FROM group_seat
                     WHERE group_id = ?1 AND name = ?2 AND retired_at IS NULL
                 )",
                params![self.group_id.as_str(), name],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// Look up the active seat currently bound to `session` inside this group.
    pub fn by_session(&self, session: &SessionId) -> Result<Option<String>, Error> {
        if !self.available {
            return Ok(None);
        }
        if self.has_session_routing {
            return self
                .conn
                .query_row(
                    "SELECT s.name
                       FROM group_session_route AS r
                       JOIN group_seat AS s
                         ON s.group_id = r.group_id AND s.name = r.seat
                      WHERE r.group_id = ?1
                        AND r.session_id = ?2
                        AND r.generation = s.generation
                        AND s.session_id = r.session_id
                        AND s.retired_at IS NULL",
                    params![self.group_id.as_str(), session.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(error::sql);
        }
        self.conn
            .query_row(
                "SELECT name FROM group_seat
                  WHERE group_id = ?1 AND session_id = ?2 AND retired_at IS NULL",
                params![self.group_id.as_str(), session.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(error::sql)
    }

    /// Read the immutable occupant-generation history for `name` in ascending generation order.
    pub fn history(&self, name: &str) -> Result<Vec<SeatHistoryEntry>, Error> {
        if !self.has_session_routing {
            return Ok(Vec::new());
        }
        let query = format!(
            "SELECT {HISTORY_COLUMNS} FROM group_seat_history
              WHERE group_id = ?1 AND seat = ?2
              ORDER BY generation ASC"
        );
        let mut stmt = self.conn.prepare(&query).map_err(error::sql)?;
        let rows = stmt
            .query_map(params![self.group_id.as_str(), name], decode_raw_history)
            .map_err(error::sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error::sql)?;
        rows.into_iter().map(validate_raw_history).collect()
    }

    /// Read all immutable occupant-generation history entries in this group.
    pub fn all_history(&self) -> Result<Vec<SeatHistoryEntry>, Error> {
        if !self.has_session_routing {
            return Ok(Vec::new());
        }
        let query = format!(
            "SELECT {HISTORY_COLUMNS} FROM group_seat_history
              WHERE group_id = ?1
              ORDER BY seat ASC, generation ASC"
        );
        let mut stmt = self.conn.prepare(&query).map_err(error::sql)?;
        let rows = stmt
            .query_map([self.group_id.as_str()], decode_raw_history)
            .map_err(error::sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error::sql)?;
        rows.into_iter().map(validate_raw_history).collect()
    }

    /// Current idle Codex binding in this group when no wake has been requested yet.
    pub fn idle_codex(&self, name: &str) -> Result<Option<SessionId>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT session_id FROM group_seat
                  WHERE group_id = ?1 AND name = ?2 AND retired_at IS NULL
                    AND session_id IS NOT NULL AND hook_provider = 'codex'
                    AND hook_busy = 0 AND wake_requested = 0",
                params![self.group_id.as_str(), name],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map(|session| session.and_then(|id| SessionId::try_new(id).ok()))
            .map_err(error::sql)
    }

    /// All seat names recorded in this group, ordered alphabetically.
    pub fn names(&self) -> Result<Vec<String>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM group_seat WHERE group_id = ?1 ORDER BY name ASC")
            .map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], |row| row.get(0))
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Every seat in this group with its group-scoped undelivered and unacknowledged counts.
    pub fn mailboxes(&self) -> Result<Vec<Mailbox>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name, seen,
                        (SELECT count(*) FROM group_message
                          WHERE group_id = group_seat.group_id
                            AND recipient = group_seat.name
                            AND ack = 0 AND delivered IS NULL),
                        (SELECT count(*) FROM group_message
                          WHERE group_id = group_seat.group_id
                            AND recipient = group_seat.name
                            AND ack = 0)
                   FROM group_seat
                  WHERE group_id = ?1
                  ORDER BY name ASC",
            )
            .map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], |row| {
            Ok(Mailbox {
                name: row.get(0)?,
                undelivered: row.get(2)?,
                unacknowledged: row.get(3)?,
                seen: row.get(1)?,
            })
        })
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
    }
}

/// Group-scoped seat mutations inside one write transaction.
pub struct GroupSeats<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupSeats<'_> {
    /// Read one seat's current state and generation inside this write transaction.
    pub fn get(&self, name: &str) -> Result<Option<GroupSeatState>, Error> {
        load_seat(self.conn, self.group_id, name)
    }

    /// Look up the active seat currently bound to `session` inside this group.
    pub fn by_session(&self, session: &SessionId) -> Result<Option<String>, Error> {
        GroupSeatsRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
            has_session_routing: true,
            has_seat_prior_seen: true,
        }
        .by_session(session)
    }

    /// Verify that the indexed session route still points `session` at
    /// `(name, expected_generation)`.
    pub fn verify_session_route(
        &self,
        name: &str,
        expected_generation: u64,
        session: &SessionId,
    ) -> Result<bool, Error> {
        verify_session_route(
            self.conn,
            self.group_id,
            name,
            expected_generation,
            session,
            true,
            true,
        )
    }

    /// Verify that `name` exists, is active (not retired) and matches `expected_generation`.
    pub fn verify_generation(
        &self,
        name: &str,
        expected_generation: u64,
    ) -> Result<GroupSeatState, Error> {
        verify_generation(self.conn, self.group_id, name, expected_generation)
    }

    /// Verify that `name` is active, matches `expected_generation` and is bound to `session`.
    pub fn verify_occupant(
        &self,
        name: &str,
        expected_generation: u64,
        session: &SessionId,
    ) -> Result<GroupSeatState, Error> {
        verify_occupant(self.conn, self.group_id, name, expected_generation, session)
    }

    /// Bind or rebind a seat in this group to an optional host session.
    ///
    /// Refuses retired seats and refuses to steal a session bound in another group. Idempotent
    /// re-joins by the same session preserve generation, hook state and waiter leases; replacing,
    /// unbinding or moving a session within this group bumps the affected occupant generations,
    /// updates indexed session routes, records seat history and clears waiter leases.
    pub fn bind(&self, name: &str, session: Option<&SessionId>) -> Result<SeatBindResult, Error> {
        self.bind_at(name, session, 0)
    }

    /// Bind or rebind a seat in this group with an explicit timestamp recorded in seat history.
    pub fn bind_at(
        &self,
        name: &str,
        session: Option<&SessionId>,
        at: i64,
    ) -> Result<SeatBindResult, Error> {
        bind_seat(self.conn, self.group_id, name, None, session, None, at)
    }

    /// Conditionally rebind or unbind an existing active seat only when its occupant generation
    /// still equals `expected_generation`.
    pub fn bind_if_generation(
        &self,
        name: &str,
        expected_generation: u64,
        session: Option<&SessionId>,
    ) -> Result<SeatBindResult, Error> {
        self.bind_if_generation_at(name, expected_generation, session, 0)
    }

    /// Conditionally rebind or unbind an existing active seat against `expected_generation` with
    /// an explicit history timestamp.
    pub fn bind_if_generation_at(
        &self,
        name: &str,
        expected_generation: u64,
        session: Option<&SessionId>,
        at: i64,
    ) -> Result<SeatBindResult, Error> {
        bind_seat(
            self.conn,
            self.group_id,
            name,
            Some(expected_generation),
            session,
            None,
            at,
        )
    }

    /// Retire an active seat against `expected_generation`, clearing its indexed route, session,
    /// hook state and waiter lease while bumping its generation and recording retirement history.
    pub fn retire(
        &self,
        name: &str,
        expected_generation: u64,
        now: i64,
    ) -> Result<GroupSeatState, Error> {
        let current = verify_generation(self.conn, self.group_id, name, expected_generation)?;
        let next_gen = checked_next_generation(current.generation)?;
        delete_route_for_seat(self.conn, self.group_id, name)?;
        self.conn
            .execute(
                "UPDATE group_seat
                    SET generation = ?3,
                        session_id = NULL,
                        hook_provider = NULL,
                        hook_busy = NULL,
                        wake_requested = 0,
                        retired_at = ?4
                  WHERE group_id = ?1 AND name = ?2 AND generation = ?5 AND retired_at IS NULL",
                params![
                    self.group_id.as_str(),
                    name,
                    generation_to_sql(next_gen)?,
                    now,
                    generation_to_sql(current.generation)?,
                ],
            )
            .map_err(error::sql)?;
        clear_waiter_for_seat(self.conn, self.group_id, name)?;
        insert_history(
            self.conn,
            self.group_id,
            name,
            next_gen,
            SeatHistoryEvent::Retire,
            None,
            current.session_id.as_ref().map(SessionId::as_str),
            now,
            current.seen,
        )?;
        Ok(GroupSeatState {
            generation: next_gen,
            session_id: None,
            hook_provider: None,
            hook_busy: None,
            wake_requested: false,
            retired_at: Some(now),
            ..current
        })
    }

    /// Release a seat's session at `expected_generation` and keep the seat and its history.
    pub fn leave(
        &self,
        name: &str,
        expected_generation: u64,
        now: i64,
    ) -> Result<GroupSeatState, Error> {
        let _ = verify_generation(self.conn, self.group_id, name, expected_generation)?;
        unbind_seat_in_group(
            self.conn,
            self.group_id,
            name,
            SeatHistoryEvent::Unbind,
            now,
        )
    }

    /// Permanently retire a planned seat that has never joined, recording generation 1 with
    /// `retired_at = Some(now)` and a `Retire` history entry so the seat ID cannot be reused.
    pub fn retire_planned(&self, name: &str, now: i64) -> Result<GroupSeatState, Error> {
        if let Some(current) = load_seat(self.conn, self.group_id, name)? {
            if current.retired_at.is_some() {
                return Err(Failure::SeatRetired(name.to_owned()).into());
            }
            return Err(Failure::StaleSeatGeneration {
                seat: name.to_owned(),
                expected: 0,
                actual: current.generation,
            }
            .into());
        }
        self.conn
            .execute(
                "INSERT INTO group_seat
                    (group_id, name, generation, session_id, seen,
                     hook_provider, hook_busy, wake_requested, retired_at)
                 VALUES (?1, ?2, 1, NULL, 0, NULL, NULL, 0, ?3)",
                params![self.group_id.as_str(), name, now],
            )
            .map_err(error::sql)?;
        insert_history(
            self.conn,
            self.group_id,
            name,
            1,
            SeatHistoryEvent::Retire,
            None,
            None,
            now,
            0,
        )?;
        Ok(GroupSeatState {
            group_id: self.group_id.clone(),
            name: name.to_owned(),
            generation: 1,
            session_id: None,
            seen: 0,
            hook_provider: None,
            hook_busy: None,
            wake_requested: false,
            retired_at: Some(now),
        })
    }

    /// Record a hook lifecycle event only for a session currently bound inside this group.
    pub fn mark_hook(
        &self,
        session: &SessionId,
        provider: HookProvider,
        busy: bool,
    ) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE group_seat
                    SET hook_provider = ?3,
                        hook_busy = ?4,
                        wake_requested = CASE
                            WHEN hook_provider = ?3 AND hook_busy = 0 AND ?4 = 0
                            THEN wake_requested
                            ELSE 0
                        END
                  WHERE group_id = ?1 AND session_id = ?2 AND retired_at IS NULL",
                params![
                    self.group_id.as_str(),
                    session.as_str(),
                    provider_wire(provider),
                    busy,
                ],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Record a hook lifecycle event only when `(name, expected_generation, session)` still holds
    /// in both the seat record and the indexed session route.
    pub fn mark_hook_for_generation(
        &self,
        name: &str,
        expected_generation: u64,
        session: &SessionId,
        provider: HookProvider,
        busy: bool,
    ) -> Result<(), Error> {
        let _ = verify_occupant(self.conn, self.group_id, name, expected_generation, session)?;
        if !verify_session_route(
            self.conn,
            self.group_id,
            name,
            expected_generation,
            session,
            true,
            true,
        )? {
            return Err(Failure::SeatSessionMismatch {
                seat: name.to_owned(),
            }
            .into());
        }
        let affected = self
            .conn
            .execute(
                "UPDATE group_seat
                    SET hook_provider = ?4,
                        hook_busy = ?5,
                        wake_requested = CASE
                            WHEN hook_provider = ?4 AND hook_busy = 0 AND ?5 = 0
                            THEN wake_requested
                            ELSE 0
                        END
                  WHERE group_id = ?1
                    AND name = ?2
                    AND generation = ?3
                    AND session_id = ?6
                    AND retired_at IS NULL",
                params![
                    self.group_id.as_str(),
                    name,
                    generation_to_sql(expected_generation)?,
                    provider_wire(provider),
                    busy,
                    session.as_str(),
                ],
            )
            .map_err(error::sql)?;
        if affected == 0 {
            return Err(Failure::SeatSessionMismatch {
                seat: name.to_owned(),
            }
            .into());
        }
        Ok(())
    }

    /// Reserve one Codex wake in this group if the observed binding is still current and idle.
    pub fn claim_codex_wake(&self, name: &str, session: &SessionId) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE group_seat SET wake_requested = 1
                  WHERE group_id = ?1 AND name = ?2 AND session_id = ?3
                    AND retired_at IS NULL AND hook_provider = 'codex'
                    AND hook_busy = 0 AND wake_requested = 0",
                params![self.group_id.as_str(), name, session.as_str()],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Reserve one Codex wake only when `(name, expected_generation, session)` is still current.
    pub fn claim_codex_wake_for_generation(
        &self,
        name: &str,
        expected_generation: u64,
        session: &SessionId,
    ) -> Result<bool, Error> {
        let _ = verify_occupant(self.conn, self.group_id, name, expected_generation, session)?;
        self.conn
            .execute(
                "UPDATE group_seat SET wake_requested = 1
                  WHERE group_id = ?1 AND name = ?2 AND generation = ?3
                    AND session_id = ?4 AND retired_at IS NULL
                    AND hook_provider = 'codex' AND hook_busy = 0
                    AND wake_requested = 0",
                params![
                    self.group_id.as_str(),
                    name,
                    generation_to_sql(expected_generation)?,
                    session.as_str(),
                ],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Refresh a seat's presence timestamp in this group by name.
    pub fn touch(&self, name: &str, now: i64) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE group_seat SET seen = ?3
                  WHERE group_id = ?1 AND name = ?2 AND retired_at IS NULL",
                params![self.group_id.as_str(), name, now],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Refresh presence only when `name` is still at `expected_generation`.
    pub fn touch_for_generation(
        &self,
        name: &str,
        expected_generation: u64,
        now: i64,
    ) -> Result<(), Error> {
        let _ = verify_generation(self.conn, self.group_id, name, expected_generation)?;
        self.conn
            .execute(
                "UPDATE group_seat SET seen = ?4
                  WHERE group_id = ?1 AND name = ?2 AND generation = ?3
                    AND retired_at IS NULL",
                params![
                    self.group_id.as_str(),
                    name,
                    generation_to_sql(expected_generation)?,
                    now,
                ],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Refresh presence only when `(name, expected_generation, session)` still matches the active
    /// indexed route.
    pub fn touch_session_for_generation(
        &self,
        name: &str,
        expected_generation: u64,
        session: &SessionId,
        now: i64,
    ) -> Result<bool, Error> {
        if !verify_session_route(
            self.conn,
            self.group_id,
            name,
            expected_generation,
            session,
            true,
            true,
        )? {
            return Ok(false);
        }
        self.conn
            .execute(
                "UPDATE group_seat SET seen = ?5
                  WHERE group_id = ?1
                    AND name = ?2
                    AND generation = ?3
                    AND session_id = ?4
                    AND retired_at IS NULL",
                params![
                    self.group_id.as_str(),
                    name,
                    generation_to_sql(expected_generation)?,
                    session.as_str(),
                    now,
                ],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Every seat in this group with its mailbox counts.
    pub fn mailboxes(&self) -> Result<Vec<Mailbox>, Error> {
        GroupSeatsRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
            has_session_routing: true,
            has_seat_prior_seen: true,
        }
        .mailboxes()
    }

    /// Unix seconds when a seat in this group last renewed presence, or `None` if absent.
    pub fn seen(&self, name: &str) -> Result<Option<i64>, Error> {
        self.conn
            .query_row(
                "SELECT seen FROM group_seat WHERE group_id = ?1 AND name = ?2",
                params![self.group_id.as_str(), name],
                |row| row.get(0),
            )
            .optional()
            .map_err(error::sql)
    }

    /// Unix seconds when an active (non-retired) seat in this group last renewed presence, or
    /// `None` if absent or retired.
    pub fn active_seen(&self, name: &str) -> Result<Option<i64>, Error> {
        self.conn
            .query_row(
                "SELECT seen FROM group_seat
                  WHERE group_id = ?1 AND name = ?2 AND retired_at IS NULL",
                params![self.group_id.as_str(), name],
                |row| row.get(0),
            )
            .optional()
            .map_err(error::sql)
    }

    /// All active (non-retired) seat names recorded in this group, ordered alphabetically.
    pub fn all_active_names(&self) -> Result<Vec<String>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name FROM group_seat
                  WHERE group_id = ?1 AND retired_at IS NULL
                  ORDER BY name ASC",
            )
            .map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], |row| row.get(0))
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Up to `limit` active (non-retired) seat names in this group, ordered alphabetically.
    pub fn active_names(&self, limit: usize) -> Result<Vec<String>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name FROM group_seat
                  WHERE group_id = ?1 AND retired_at IS NULL
                  ORDER BY name ASC
                  LIMIT ?2",
            )
            .map_err(error::sql)?;
        stmt.query_map(
            params![
                self.group_id.as_str(),
                i64::try_from(limit).unwrap_or(i64::MAX),
            ],
            |row| row.get(0),
        )
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
    }

    /// All seat names recorded in this group, ordered alphabetically.
    pub fn all_names(&self) -> Result<Vec<String>, Error> {
        GroupSeatsRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
            has_session_routing: true,
            has_seat_prior_seen: true,
        }
        .names()
    }

    /// Up to `limit` seat names in this group, ordered alphabetically.
    pub fn names(&self, limit: usize) -> Result<Vec<String>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM group_seat WHERE group_id = ?1 ORDER BY name ASC LIMIT ?2")
            .map_err(error::sql)?;
        stmt.query_map(
            params![
                self.group_id.as_str(),
                i64::try_from(limit).unwrap_or(i64::MAX),
            ],
            |row| row.get(0),
        )
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
    }
}

struct RawSeatRow {
    group_id: String,
    name: String,
    generation: i64,
    session_id: Option<String>,
    seen: i64,
    hook_provider: Option<String>,
    hook_busy: Option<bool>,
    wake_requested: bool,
    retired_at: Option<i64>,
}

struct RawSeatHistoryRow {
    group_id: String,
    seat: String,
    generation: i64,
    event: String,
    session_id: Option<String>,
    replaced_session_id: Option<String>,
    at: i64,
}

/// Look up which active (non-retired, non-closed) group seat currently owns `session`.
///
/// Uses the indexed `group_session_route` table when present and verifies that the route's
/// generation and session binding match `group_seat` and that the owning group is not closed.
pub(super) fn session_route(
    conn: &Connection,
    session: &SessionId,
    available: bool,
    has_session_routing: bool,
) -> Result<Option<GroupSeatState>, Error> {
    if !available {
        return Ok(None);
    }
    let raw = if has_session_routing {
        conn.query_row(
            "SELECT s.group_id, s.name, s.generation, s.session_id, s.seen,
                    s.hook_provider, s.hook_busy, s.wake_requested, s.retired_at
               FROM group_session_route AS r
               JOIN group_seat AS s
                 ON s.group_id = r.group_id AND s.name = r.seat
               JOIN group_record AS g
                 ON g.group_id = s.group_id
              WHERE r.session_id = ?1
                AND r.generation = s.generation
                AND s.session_id = r.session_id
                AND s.retired_at IS NULL
                AND g.lifecycle != 'closed'",
            [session.as_str()],
            decode_raw_seat,
        )
        .optional()
        .map_err(error::sql)?
    } else {
        conn.query_row(
            "SELECT s.group_id, s.name, s.generation, s.session_id, s.seen,
                    s.hook_provider, s.hook_busy, s.wake_requested, s.retired_at
               FROM group_seat AS s
               JOIN group_record AS g ON g.group_id = s.group_id
              WHERE s.session_id = ?1
                AND s.retired_at IS NULL
                AND g.lifecycle != 'closed'",
            [session.as_str()],
            decode_raw_seat,
        )
        .optional()
        .map_err(error::sql)?
    };
    raw.map(validate_raw_seat).transpose()
}

/// Verify that `session` is currently routed to `(group_id, seat, expected_generation)` on an
/// active, non-retired seat in a non-closed group.
pub(super) fn verify_session_route(
    conn: &Connection,
    group_id: &GroupId,
    seat_name: &str,
    expected_generation: u64,
    session: &SessionId,
    available: bool,
    has_session_routing: bool,
) -> Result<bool, Error> {
    let Some(bound) = session_route(conn, session, available, has_session_routing)? else {
        return Ok(false);
    };
    Ok(bound.group_id == *group_id
        && bound.name == seat_name
        && bound.generation == expected_generation
        && bound.session_id.as_ref() == Some(session))
}

/// Read all occupant-generation history entries involving `session` (as bound or replaced).
pub(super) fn session_history(
    conn: &Connection,
    session: &SessionId,
    has_session_routing: bool,
) -> Result<Vec<SeatHistoryEntry>, Error> {
    if !has_session_routing {
        return Ok(Vec::new());
    }
    let query = format!(
        "SELECT {HISTORY_COLUMNS} FROM group_seat_history
          WHERE session_id = ?1 OR replaced_session_id = ?1
          ORDER BY at ASC, group_id ASC, seat ASC, generation ASC"
    );
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let rows = stmt
        .query_map([session.as_str()], decode_raw_history)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter().map(validate_raw_history).collect()
}

/// Clear active indexed routes, session bindings and waiter leases when a group closes, bumping
/// generation and recording `group_close` history so closed groups hold no live host sessions.
pub(super) fn release_sessions_on_close(
    conn: &Connection,
    group_id: &GroupId,
    at: i64,
) -> Result<(), Error> {
    let mut stmt = conn
        .prepare(
            "SELECT name, generation, session_id, seen FROM group_seat
              WHERE group_id = ?1 AND session_id IS NOT NULL
              ORDER BY name ASC",
        )
        .map_err(error::sql)?;
    let bound: Vec<(String, i64, String, i64)> = stmt
        .query_map([group_id.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)?;
    drop(stmt);

    conn.execute(
        "DELETE FROM group_session_route WHERE group_id = ?1",
        [group_id.as_str()],
    )
    .map_err(error::sql)?;
    conn.execute(
        "UPDATE group_hook_waiter
            SET generation = NULL, session_id = NULL, pid = NULL,
                heartbeat = NULL, expires_at = NULL
          WHERE group_id = ?1 AND session_id IS NOT NULL",
        [group_id.as_str()],
    )
    .map_err(error::sql)?;

    for (name, raw_gen, prior_session, prior_seen) in bound {
        let current_gen = u64::try_from(raw_gen)
            .ok()
            .filter(|value| *value >= 1)
            .ok_or_else(|| Failure::HomeCorrupt("invalid group_seat.generation".to_owned()))?;
        let next_gen = checked_next_generation(current_gen)?;
        conn.execute(
            "UPDATE group_seat
                SET generation = ?3,
                    session_id = NULL,
                    hook_provider = NULL,
                    hook_busy = NULL,
                    wake_requested = 0
              WHERE group_id = ?1 AND name = ?2",
            params![group_id.as_str(), &name, generation_to_sql(next_gen)?],
        )
        .map_err(error::sql)?;
        insert_history(
            conn,
            group_id,
            &name,
            next_gen,
            SeatHistoryEvent::GroupClose,
            None,
            Some(&prior_session),
            at,
            prior_seen,
        )?;
    }
    Ok(())
}

pub(super) fn load_seat(
    conn: &Connection,
    group_id: &GroupId,
    name: &str,
) -> Result<Option<GroupSeatState>, Error> {
    let query = format!("SELECT {SEAT_COLUMNS} FROM group_seat WHERE group_id = ?1 AND name = ?2");
    let raw = conn
        .query_row(&query, params![group_id.as_str(), name], decode_raw_seat)
        .optional()
        .map_err(error::sql)?;
    raw.map(validate_raw_seat).transpose()
}

/// Refuse a missing, retired or stale occupant from a seat the caller already read.
///
/// `name` is the requested seat and is the name on the refusal. `None` means the seat was not
/// found. This does not read the database, so a snapshot with no seat tables and a connection
/// read share one check.
pub(crate) fn verify_loaded_generation(
    seat: Option<GroupSeatState>,
    name: &str,
    expected_generation: u64,
) -> Result<GroupSeatState, Error> {
    let Some(seat) = seat else {
        return Err(Failure::SeatNotFound(name.to_owned()).into());
    };
    if seat.retired_at.is_some() {
        return Err(Failure::SeatRetired(name.to_owned()).into());
    }
    if seat.generation != expected_generation {
        return Err(Failure::StaleSeatGeneration {
            seat: name.to_owned(),
            expected: expected_generation,
            actual: seat.generation,
        }
        .into());
    }
    Ok(seat)
}

pub(super) fn verify_generation(
    conn: &Connection,
    group_id: &GroupId,
    name: &str,
    expected_generation: u64,
) -> Result<GroupSeatState, Error> {
    verify_loaded_generation(load_seat(conn, group_id, name)?, name, expected_generation)
}

pub(super) fn verify_occupant(
    conn: &Connection,
    group_id: &GroupId,
    name: &str,
    expected_generation: u64,
    session: &SessionId,
) -> Result<GroupSeatState, Error> {
    let seat = verify_generation(conn, group_id, name, expected_generation)?;
    if seat.session_id.as_ref() != Some(session) {
        return Err(Failure::SeatSessionMismatch {
            seat: name.to_owned(),
        }
        .into());
    }
    Ok(seat)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bind_seat(
    conn: &Connection,
    group_id: &GroupId,
    name: &str,
    expected_generation: Option<u64>,
    session: Option<&SessionId>,
    event_override: Option<SeatHistoryEvent>,
    at: i64,
) -> Result<SeatBindResult, Error> {
    let existing = load_seat(conn, group_id, name)?;
    if let Some(expected) = expected_generation {
        let Some(ref current) = existing else {
            return Err(Failure::SeatNotFound(name.to_owned()).into());
        };
        if current.retired_at.is_some() {
            return Err(Failure::SeatRetired(name.to_owned()).into());
        }
        if current.generation != expected {
            return Err(Failure::StaleSeatGeneration {
                seat: name.to_owned(),
                expected,
                actual: current.generation,
            }
            .into());
        }
    } else if let Some(ref current) = existing
        && current.retired_at.is_some()
    {
        return Err(Failure::SeatRetired(name.to_owned()).into());
    }

    let session_str = session.map(SessionId::as_str);
    if let Some(session_value) = session_str {
        let route_holder: Option<(String, String)> = conn
            .query_row(
                "SELECT group_id, seat FROM group_session_route WHERE session_id = ?1",
                [session_value],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(error::sql)?;
        let seat_holder: Option<(String, String)> = conn
            .query_row(
                "SELECT group_id, name FROM group_seat WHERE session_id = ?1",
                [session_value],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(error::sql)?;
        let mut holders = Vec::with_capacity(2);
        if let Some(holder) = route_holder {
            holders.push(holder);
        }
        if let Some(holder) = seat_holder
            && !holders.contains(&holder)
        {
            holders.push(holder);
        }
        for (holder_group, holder_seat) in holders {
            if holder_group != group_id.as_str() {
                return Err(Failure::CrossGroupConflict(
                    "session already holds a seat in another group; if that seat is not on its roster, give it up first with `formation mail leave`",
                )
                .into());
            }
            if holder_seat != name {
                unbind_seat_in_group(conn, group_id, &holder_seat, SeatHistoryEvent::Unbind, at)?;
            }
        }
    }

    let prior = existing
        .as_ref()
        .and_then(|seat| seat.session_id.as_ref().map(|id| id.as_str().to_owned()));

    match existing {
        None => {
            conn.execute(
                "INSERT INTO group_seat (group_id, name, generation, session_id, seen)
                 VALUES (?1, ?2, 1, ?3, 0)",
                params![group_id.as_str(), name, session_str],
            )
            .map_err(error::sql)?;
            if let Some(session_value) = session_str {
                insert_route(conn, session_value, group_id, name, 1, at)?;
            }
            insert_history(
                conn,
                group_id,
                name,
                1,
                event_override.unwrap_or(SeatHistoryEvent::Join),
                session_str,
                None,
                at,
                0,
            )?;
        }
        Some(current) => {
            let same_session = current.session_id.as_ref().map(SessionId::as_str) == session_str;
            if !same_session {
                let next_gen = checked_next_generation(current.generation)?;
                delete_route_for_seat(conn, group_id, name)?;
                conn.execute(
                    "UPDATE group_seat
                        SET generation = ?3,
                            session_id = ?4,
                            hook_provider = NULL,
                            hook_busy = NULL,
                            wake_requested = 0,
                            seen = 0
                      WHERE group_id = ?1 AND name = ?2",
                    params![
                        group_id.as_str(),
                        name,
                        generation_to_sql(next_gen)?,
                        session_str,
                    ],
                )
                .map_err(error::sql)?;
                clear_waiter_for_seat(conn, group_id, name)?;
                if let Some(session_value) = session_str {
                    insert_route(conn, session_value, group_id, name, next_gen, at)?;
                }
                let default_event = if session_str.is_some() {
                    SeatHistoryEvent::Rebind
                } else {
                    SeatHistoryEvent::Unbind
                };
                insert_history(
                    conn,
                    group_id,
                    name,
                    next_gen,
                    event_override.unwrap_or(default_event),
                    session_str,
                    prior.as_deref(),
                    at,
                    current.seen,
                )?;
            }
        }
    }

    let updated = load_seat(conn, group_id, name)?
        .ok_or_else(|| Failure::HomeCorrupt(format!("missing seat {name} after bind")))?;
    let replaced_session = match (prior, session_str) {
        (Some(old), Some(new)) if old == new => None,
        (Some(old), _) => Some(old),
        (None, _) => None,
    };
    Ok(SeatBindResult {
        seat: updated,
        replaced_session,
    })
}

pub(super) fn unbind_seat_in_group(
    conn: &Connection,
    group_id: &GroupId,
    name: &str,
    event: SeatHistoryEvent,
    at: i64,
) -> Result<GroupSeatState, Error> {
    let Some(current) = load_seat(conn, group_id, name)? else {
        return Err(Failure::SeatNotFound(name.to_owned()).into());
    };
    let next_gen = checked_next_generation(current.generation)?;
    delete_route_for_seat(conn, group_id, name)?;
    conn.execute(
        "UPDATE group_seat
            SET generation = ?3,
                session_id = NULL,
                hook_provider = NULL,
                hook_busy = NULL,
                wake_requested = 0,
                seen = 0
          WHERE group_id = ?1 AND name = ?2",
        params![group_id.as_str(), name, generation_to_sql(next_gen)?],
    )
    .map_err(error::sql)?;
    clear_waiter_for_seat(conn, group_id, name)?;
    insert_history(
        conn,
        group_id,
        name,
        next_gen,
        event,
        None,
        current.session_id.as_ref().map(SessionId::as_str),
        at,
        current.seen,
    )?;
    Ok(GroupSeatState {
        generation: next_gen,
        session_id: None,
        seen: 0,
        hook_provider: None,
        hook_busy: None,
        wake_requested: false,
        ..current
    })
}

fn insert_route(
    conn: &Connection,
    session_id: &str,
    group_id: &GroupId,
    seat: &str,
    generation: u64,
    bound_at: i64,
) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO group_session_route (session_id, group_id, seat, generation, bound_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            session_id,
            group_id.as_str(),
            seat,
            generation_to_sql(generation)?,
            bound_at,
        ],
    )
    .map_err(error::sql)?;
    Ok(())
}

fn delete_route_for_seat(conn: &Connection, group_id: &GroupId, seat: &str) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM group_session_route WHERE group_id = ?1 AND seat = ?2",
        params![group_id.as_str(), seat],
    )
    .map_err(error::sql)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_history(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
    generation: u64,
    event: SeatHistoryEvent,
    session_id: Option<&str>,
    replaced_session_id: Option<&str>,
    at: i64,
    prior_seen: i64,
) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO group_seat_history (
            group_id, seat, generation, event, session_id, replaced_session_id, at, prior_seen
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            group_id.as_str(),
            seat,
            generation_to_sql(generation)?,
            event.as_str(),
            session_id,
            replaced_session_id,
            at,
            prior_seen.max(0),
        ],
    )
    .map_err(error::sql)?;
    Ok(())
}

pub(super) fn clear_waiter_for_seat(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
) -> Result<(), Error> {
    conn.execute(
        "UPDATE group_hook_waiter
            SET generation = NULL, session_id = NULL, pid = NULL,
                heartbeat = NULL, expires_at = NULL
          WHERE group_id = ?1 AND seat = ?2",
        params![group_id.as_str(), seat],
    )
    .map_err(error::sql)?;
    Ok(())
}

pub(super) fn generation_to_sql(generation: u64) -> Result<i64, Error> {
    i64::try_from(generation).map_err(|_| {
        Failure::HomeCorrupt("seat generation exceeds SQLite integer range".to_owned()).into()
    })
}

fn checked_next_generation(current: u64) -> Result<u64, Error> {
    current
        .checked_add(1)
        .ok_or_else(|| Failure::HomeCorrupt("seat generation overflow".to_owned()).into())
}

fn provider_wire(provider: HookProvider) -> &'static str {
    match provider {
        HookProvider::Claude => "claude",
        HookProvider::Codex => "codex",
        HookProvider::Antigravity => "antigravity",
    }
}

fn decode_raw_seat(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawSeatRow> {
    Ok(RawSeatRow {
        group_id: row.get(0)?,
        name: row.get(1)?,
        generation: row.get(2)?,
        session_id: row.get(3)?,
        seen: row.get(4)?,
        hook_provider: row.get(5)?,
        hook_busy: row.get(6)?,
        wake_requested: row.get(7)?,
        retired_at: row.get(8)?,
    })
}

fn validate_raw_seat(raw: RawSeatRow) -> Result<GroupSeatState, Error> {
    let group_id = GroupId::try_new(raw.group_id)
        .map_err(|_| Failure::HomeCorrupt("invalid group_seat.group_id".to_owned()))?;
    let generation = u64::try_from(raw.generation)
        .ok()
        .filter(|value| *value >= 1)
        .ok_or_else(|| Failure::HomeCorrupt("invalid group_seat.generation".to_owned()))?;
    let session_id = raw
        .session_id
        .map(|value| {
            SessionId::try_new(value)
                .map_err(|_| Failure::HomeCorrupt("invalid group_seat.session_id".to_owned()))
        })
        .transpose()?;
    let hook_provider = raw
        .hook_provider
        .map(|value| match value.as_str() {
            "claude" => Ok(HookProvider::Claude),
            "codex" => Ok(HookProvider::Codex),
            "antigravity" => Ok(HookProvider::Antigravity),
            other => Err(Failure::HomeCorrupt(format!(
                "invalid group_seat.hook_provider: {other}"
            ))),
        })
        .transpose()?;
    Ok(GroupSeatState {
        group_id,
        name: raw.name,
        generation,
        session_id,
        seen: raw.seen,
        hook_provider,
        hook_busy: raw.hook_busy,
        wake_requested: raw.wake_requested,
        retired_at: raw.retired_at,
    })
}

fn decode_raw_history(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawSeatHistoryRow> {
    Ok(RawSeatHistoryRow {
        group_id: row.get(0)?,
        seat: row.get(1)?,
        generation: row.get(2)?,
        event: row.get(3)?,
        session_id: row.get(4)?,
        replaced_session_id: row.get(5)?,
        at: row.get(6)?,
    })
}

fn validate_raw_history(raw: RawSeatHistoryRow) -> Result<SeatHistoryEntry, Error> {
    let group_id = GroupId::try_new(raw.group_id)
        .map_err(|_| Failure::HomeCorrupt("invalid group_seat_history.group_id".to_owned()))?;
    let generation = u64::try_from(raw.generation)
        .ok()
        .filter(|value| *value >= 1)
        .ok_or_else(|| Failure::HomeCorrupt("invalid group_seat_history.generation".to_owned()))?;
    let event = SeatHistoryEvent::from_wire(&raw.event).ok_or_else(|| {
        Failure::HomeCorrupt(format!("invalid group_seat_history.event: {}", raw.event))
    })?;
    let session_id = raw
        .session_id
        .map(|value| {
            SessionId::try_new(value).map_err(|_| {
                Failure::HomeCorrupt("invalid group_seat_history.session_id".to_owned())
            })
        })
        .transpose()?;
    let replaced_session_id = raw
        .replaced_session_id
        .map(|value| {
            SessionId::try_new(value).map_err(|_| {
                Failure::HomeCorrupt("invalid group_seat_history.replaced_session_id".to_owned())
            })
        })
        .transpose()?;
    Ok(SeatHistoryEntry {
        group_id,
        seat: raw.seat,
        generation,
        event,
        session_id,
        replaced_session_id,
        at: raw.at,
    })
}
