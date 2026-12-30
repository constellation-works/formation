//! Group-scoped watch definitions, handovers, probe failures and reader leases.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::{
    GroupId, NewWatch, WatchEntry, WatchHandover, WatchLeaseStatus, WatchRole, WatchState,
};
use crate::error;
use crate::repository::watch::entry;
use crate::repository::watch_reader::participant;

/// SQL: an enabled watch in group `?1` names seat `?2`, and nobody reads the group's watches at
/// `?3`: there is no stop mark and no live reader lease.
macro_rules! group_seat_lacks_reader {
    () => {
        "EXISTS (
            SELECT 1
              FROM group_watch_set AS e
              JOIN group_watch_reader AS r ON r.group_id = e.group_id
             WHERE e.group_id = ?1
               AND e.state = 'on'
               AND r.stopped_at IS NULL
               AND (e.recipient = ?2 OR e.added_by = ?2)
               AND NOT EXISTS (
                   SELECT 1 FROM group_watch_participant AS p
                    WHERE p.group_id = r.group_id
                      AND p.id = r.reader_id
                      AND p.expires_at > ?3
               )
         )"
    };
}

/// Watch set and reader lease state visible in one group's snapshot.
pub struct GroupWatchRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupWatchRead<'_> {
    /// Reader state and standbys for this group as of `now`.
    pub fn readers(&self, now: i64) -> Result<WatchLeaseStatus, Error> {
        if !self.available {
            return Ok(WatchLeaseStatus::default());
        }
        readers(self.conn, self.group_id, now)
    }

    /// Whether invocation `id` still owns this group's live reader lease at `now`.
    pub fn holds_lease(&self, id: i64, now: i64) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        holds_lease(self.conn, self.group_id, id, now)
    }

    /// Whether `seat` receives or added an enabled watch that nobody reads at `now`.
    pub fn lacks_reader(&self, seat: &str, now: i64) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        lacks_reader(self.conn, self.group_id, seat, now)
    }

    /// Every watch in this group, ordered by name and then recipient.
    pub fn list(&self) -> Result<Vec<WatchEntry>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        list(self.conn, self.group_id)
    }
}

/// Group-scoped watch definitions, handovers and failures inside one write transaction.
pub struct GroupWatch<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupWatch<'_> {
    /// Fence old reads and retain probe history when reporting responsibility moves.
    pub fn transfer(&self, old: &str, new: &str, name: &str) -> Result<(), Error> {
        let revision = next_revision(self.conn, self.group_id)?;
        self.conn
            .execute(
                "UPDATE group_watch_set SET recipient = ?4, revision = ?5
                  WHERE group_id = ?1 AND recipient = ?2 AND name = ?3",
                params![self.group_id.as_str(), old, name, new, revision],
            )
            .map_err(error::sql)?;
        for statement in [
            "UPDATE group_watch_handover SET seat=?4 WHERE group_id=?1 AND seat=?2 AND probe=?3",
            "UPDATE group_watch_failure SET seat=?4 WHERE group_id=?1 AND seat=?2 AND probe=?3",
        ] {
            self.conn
                .execute(statement, params![self.group_id.as_str(), old, name, new])
                .map_err(error::sql)?;
        }
        Ok(())
    }
}

impl GroupWatch<'_> {
    /// Every watch in this group, ordered by name and then recipient.
    pub fn list(&self) -> Result<Vec<WatchEntry>, Error> {
        list(self.conn, self.group_id)
    }

    /// Reader state and standbys for this group as of `now` inside this write transaction.
    pub fn readers(&self, now: i64) -> Result<WatchLeaseStatus, Error> {
        readers(self.conn, self.group_id, now)
    }

    /// Record a read if the watch in this group still has the revision the reader ran.
    pub fn record_read(&self, watch: &WatchEntry, now: i64, result: &str) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE group_watch_set SET last_read = ?5, last_result = ?6
                  WHERE group_id = ?1 AND recipient = ?2 AND name = ?3
                    AND revision = ?4 AND state = 'on'",
                params![
                    self.group_id.as_str(),
                    watch.recipient,
                    watch.name,
                    watch.revision,
                    now,
                    result,
                ],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Set a watch in this group, replacing one with the same `(recipient, name)` in place.
    pub fn put(&self, watch: &NewWatch<'_>) -> Result<bool, Error> {
        let replaced = self
            .conn
            .query_row(
                "SELECT 1 FROM group_watch_set
                  WHERE group_id = ?1 AND recipient = ?2 AND name = ?3",
                params![self.group_id.as_str(), watch.recipient, watch.name],
                |_| Ok(()),
            )
            .optional()
            .map_err(error::sql)?
            .is_some();
        let revision = next_revision(self.conn, self.group_id)?;
        self.conn
            .execute(
                "INSERT INTO group_watch_set
                    (group_id, recipient, name, command, cwd, every, state,
                     added_by, added_at, revision)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'on', ?7, ?8, ?9)
                 ON CONFLICT(group_id, recipient, name) DO UPDATE SET
                    command = excluded.command,
                    cwd = excluded.cwd,
                    every = excluded.every,
                    state = 'on',
                    added_by = excluded.added_by,
                    added_at = excluded.added_at,
                    last_read = NULL,
                    last_result = NULL,
                    revision = excluded.revision",
                params![
                    self.group_id.as_str(),
                    watch.recipient,
                    watch.name,
                    watch.command,
                    watch.cwd,
                    watch.every,
                    watch.added_by,
                    watch.added_at,
                    revision,
                ],
            )
            .map_err(error::sql)?;
        if replaced {
            self.clear_failure(watch.recipient, watch.name)?;
        }
        Ok(replaced)
    }

    /// Drop a watch in this group with its remembered fingerprints and failure record.
    pub fn remove(&self, recipient: &str, name: &str) -> Result<Option<usize>, Error> {
        let removed = self
            .conn
            .execute(
                "DELETE FROM group_watch_set
                  WHERE group_id = ?1 AND recipient = ?2 AND name = ?3",
                params![self.group_id.as_str(), recipient, name],
            )
            .map_err(error::sql)?;
        if removed == 0 {
            return Ok(None);
        }
        let forgotten = self
            .conn
            .execute(
                "DELETE FROM group_watch_handover
                  WHERE group_id = ?1 AND seat = ?2 AND probe = ?3",
                params![self.group_id.as_str(), recipient, name],
            )
            .map_err(error::sql)?;
        self.clear_failure(recipient, name)?;
        Ok(Some(forgotten))
    }

    /// Switch a watch in this group on or paused.
    pub fn set_state(
        &self,
        recipient: &str,
        name: &str,
        state: WatchState,
    ) -> Result<Option<bool>, Error> {
        let revision = next_revision(self.conn, self.group_id)?;
        let changed = self
            .conn
            .execute(
                "UPDATE group_watch_set SET state = ?4, revision = ?5
                  WHERE group_id = ?1 AND recipient = ?2 AND name = ?3 AND state != ?4",
                params![
                    self.group_id.as_str(),
                    recipient,
                    name,
                    state.as_str(),
                    revision,
                ],
            )
            .map_err(error::sql)?;
        if changed == 1 {
            return Ok(Some(true));
        }
        let exists = self
            .conn
            .query_row(
                "SELECT 1 FROM group_watch_set
                  WHERE group_id = ?1 AND recipient = ?2 AND name = ?3",
                params![self.group_id.as_str(), recipient, name],
                |_| Ok(()),
            )
            .optional()
            .map_err(error::sql)?
            .is_some();
        Ok(exists.then_some(false))
    }

    /// Record `fingerprint` as handed over for `(seat, probe)` in this group.
    pub fn mark_handed(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
        handed_at: i64,
    ) -> Result<bool, Error> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO group_watch_handover
                    (group_id, seat, probe, fingerprint, handed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![self.group_id.as_str(), seat, probe, fingerprint, handed_at],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Remembered fingerprints for `(seat, probe)` in this group.
    pub fn remembered(&self, seat: &str, probe: &str) -> Result<Vec<WatchHandover>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT fingerprint, absent_reads FROM group_watch_handover
                  WHERE group_id = ?1 AND seat = ?2 AND probe = ?3
                  ORDER BY fingerprint ASC",
            )
            .map_err(error::sql)?;
        stmt.query_map(params![self.group_id.as_str(), seat, probe], |row| {
            Ok(WatchHandover {
                fingerprint: row.get(0)?,
                absent_reads: row.get(1)?,
            })
        })
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
    }

    /// Update the consecutive absent-read count for one remembered fingerprint in this group.
    pub fn set_absent_reads(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
        absent_reads: u32,
    ) -> Result<(), Error> {
        self.conn
            .execute(
                "UPDATE group_watch_handover SET absent_reads = ?5
                  WHERE group_id = ?1 AND seat = ?2 AND probe = ?3 AND fingerprint = ?4",
                params![
                    self.group_id.as_str(),
                    seat,
                    probe,
                    fingerprint,
                    absent_reads,
                ],
            )
            .map(|_| ())
            .map_err(error::sql)
    }

    /// Forget one remembered fingerprint in this group.
    pub fn forget_handed(&self, seat: &str, probe: &str, fingerprint: &str) -> Result<bool, Error> {
        self.conn
            .execute(
                "DELETE FROM group_watch_handover
                  WHERE group_id = ?1 AND seat = ?2 AND probe = ?3 AND fingerprint = ?4",
                params![self.group_id.as_str(), seat, probe, fingerprint],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Record an active failure for `(seat, probe)` in this group if none is currently recorded.
    pub fn record_failure(
        &self,
        seat: &str,
        probe: &str,
        message: &str,
        failed_at: i64,
    ) -> Result<bool, Error> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO group_watch_failure
                    (group_id, seat, probe, error, failed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![self.group_id.as_str(), seat, probe, message, failed_at],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Clear any active failure for `(seat, probe)` in this group after a successful read.
    pub fn clear_failure(&self, seat: &str, probe: &str) -> Result<(), Error> {
        self.conn
            .execute(
                "DELETE FROM group_watch_failure
                  WHERE group_id = ?1 AND seat = ?2 AND probe = ?3",
                params![self.group_id.as_str(), seat, probe],
            )
            .map(|_| ())
            .map_err(error::sql)
    }
}

/// Group-scoped watch reader lease mutations inside one write transaction.
pub struct GroupWatchLease<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupWatchLease<'_> {
    /// Register a new reader invocation in this group, reopening if stopped, and claim a vacant
    /// lease using a per-group monotonic participant ID.
    pub fn register(
        &self,
        seat: &str,
        pid: u32,
        now: i64,
        expires_at: i64,
    ) -> Result<(i64, WatchRole), Error> {
        ensure_reader_row(self.conn, self.group_id)?;
        self.conn
            .execute(
                "UPDATE group_watch_reader SET stopped_at = NULL WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        let id = super::next_watch_participant_id(self.conn, self.group_id)?;
        self.conn
            .execute(
                "INSERT INTO group_watch_participant
                    (group_id, id, seat, pid, heartbeat, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![self.group_id.as_str(), id, seat, pid, now, expires_at],
            )
            .map_err(error::sql)?;
        Ok((id, self.claim(id, now)?))
    }

    /// Claim the reader lease for a seat whose watches nobody reads, and return the participant ID.
    ///
    /// Unlike [`Self::register`] it keeps a stop mark, and it never becomes or passes a standby:
    /// with a live registration of either role it registers nothing.
    pub fn register_vacant(
        &self,
        seat: &str,
        pid: u32,
        now: i64,
        expires_at: i64,
    ) -> Result<Option<i64>, Error> {
        if !lacks_reader(self.conn, self.group_id, seat, now)?
            || !readers(self.conn, self.group_id, now)?.standbys.is_empty()
        {
            return Ok(None);
        }
        let (id, _) = self.register(seat, pid, now, expires_at)?;
        Ok(Some(id))
    }

    /// Observe or claim this group's reader lease, optionally renewing the live registration.
    pub fn pulse(
        &self,
        id: i64,
        now: i64,
        renew_until: Option<i64>,
    ) -> Result<Option<WatchRole>, Error> {
        if let Some(expires_at) = renew_until {
            self.conn
                .execute(
                    "UPDATE group_watch_participant SET heartbeat = ?3, expires_at = ?4
                      WHERE group_id = ?1 AND id = ?2 AND expires_at > ?3",
                    params![self.group_id.as_str(), id, now, expires_at],
                )
                .map_err(error::sql)?;
        }
        let reader = self
            .conn
            .query_row(
                "SELECT reader_id FROM group_watch_reader
                  WHERE group_id = ?1
                    AND EXISTS (
                        SELECT 1 FROM group_watch_participant
                         WHERE group_id = ?1 AND id = ?2 AND expires_at > ?3
                    )",
                params![self.group_id.as_str(), id, now],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(error::sql)?;
        let Some(reader) = reader else {
            return Ok(None);
        };
        if reader == Some(id) {
            return Ok(Some(WatchRole::Reader));
        }
        self.claim(id, now).map(Some)
    }

    /// Check this group's lease in the same transaction that commits a probe result.
    pub fn holds_lease(&self, id: i64, now: i64) -> Result<bool, Error> {
        holds_lease(self.conn, self.group_id, id, now)
    }

    /// Release only this invocation's registration and any lease it holds in this group.
    pub fn leave(&self, id: i64, now: i64) -> Result<(), Error> {
        self.conn
            .execute(
                "UPDATE group_watch_reader
                    SET reader_id = NULL,
                        released_at = (
                            SELECT min(expires_at, ?3)
                              FROM group_watch_participant
                             WHERE group_id = ?1 AND id = ?2
                        )
                  WHERE group_id = ?1 AND reader_id = ?2",
                params![self.group_id.as_str(), id, now],
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "DELETE FROM group_watch_participant WHERE group_id = ?1 AND id = ?2",
                params![self.group_id.as_str(), id],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Claim one stopped-reader notice for an eligible seat strictly within this group.
    pub fn claim_stopped_notice(&self, seat: &str, now: i64) -> Result<Option<(i64, i64)>, Error> {
        let state: Option<(i64, i64)> = self
            .conn
            .query_row(
                concat!(
                    "SELECT count(*),
                            coalesce(
                                (SELECT p.expires_at FROM group_watch_participant AS p
                                  WHERE p.group_id = r.group_id AND p.id = r.reader_id),
                                r.released_at,
                                min(w.added_at)
                            )
                       FROM group_watch_set AS w
                       JOIN group_watch_reader AS r ON r.group_id = w.group_id
                      WHERE w.group_id = ?1 AND w.state = 'on' AND ",
                    group_seat_lacks_reader!(),
                    " HAVING count(*) > 0"
                ),
                params![self.group_id.as_str(), seat, now],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(error::sql)?;
        if let Some(state) = state {
            let inserted = self
                .conn
                .execute(
                    "INSERT OR IGNORE INTO group_watch_notice (group_id, seat) VALUES (?1, ?2)",
                    params![self.group_id.as_str(), seat],
                )
                .map_err(error::sql)?;
            if inserted == 1 {
                return Ok(Some(state));
            }
        }
        Ok(None)
    }

    /// Mark this group's watch reader stopped and invalidate every invocation in this group only.
    pub fn stop(&self, now: i64) -> Result<(), Error> {
        stop_group_reader(self.conn, self.group_id, now)
    }

    fn claim(&self, id: i64, now: i64) -> Result<WatchRole, Error> {
        let claimed = self
            .conn
            .execute(
                "UPDATE group_watch_reader SET reader_id = ?2, released_at = NULL
                  WHERE group_id = ?1
                    AND NOT EXISTS (
                        SELECT 1 FROM group_watch_participant AS p
                         WHERE p.group_id = group_watch_reader.group_id
                           AND p.id = group_watch_reader.reader_id
                           AND p.expires_at > ?3
                    )",
                params![self.group_id.as_str(), id, now],
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "DELETE FROM group_watch_participant
                  WHERE group_id = ?1
                    AND expires_at <= ?2
                    AND id IS NOT (
                        SELECT reader_id FROM group_watch_reader WHERE group_id = ?1
                    )",
                params![self.group_id.as_str(), now],
            )
            .map_err(error::sql)?;
        if claimed == 1 {
            self.conn
                .execute(
                    "DELETE FROM group_watch_notice WHERE group_id = ?1",
                    [self.group_id.as_str()],
                )
                .map_err(error::sql)?;
            Ok(WatchRole::Reader)
        } else {
            Ok(WatchRole::Standby)
        }
    }
}

/// Stop any active watch reader lease when a group closes, without touching other groups.
pub(super) fn stop_reader_on_close(
    conn: &Connection,
    group_id: &GroupId,
    now: i64,
) -> Result<(), Error> {
    conn.execute(
        "UPDATE group_watch_reader
            SET reader_id = NULL, stopped_at = coalesce(stopped_at, ?2)
          WHERE group_id = ?1",
        params![group_id.as_str(), now],
    )
    .map_err(error::sql)?;
    conn.execute(
        "DELETE FROM group_watch_participant WHERE group_id = ?1",
        [group_id.as_str()],
    )
    .map_err(error::sql)?;
    Ok(())
}

fn stop_group_reader(conn: &Connection, group_id: &GroupId, now: i64) -> Result<(), Error> {
    ensure_reader_row(conn, group_id)?;
    stop_reader_on_close(conn, group_id, now)
}

fn ensure_reader_row(conn: &Connection, group_id: &GroupId) -> Result<(), Error> {
    conn.execute(
        "INSERT OR IGNORE INTO group_watch_reader (group_id) VALUES (?1)",
        [group_id.as_str()],
    )
    .map_err(error::sql)?;
    Ok(())
}

fn next_revision(conn: &Connection, group_id: &GroupId) -> Result<i64, Error> {
    ensure_reader_row(conn, group_id)?;
    // Older transfers could leave live revisions ahead of the group counter.
    conn.query_row(
        "UPDATE group_watch_reader
            SET revision = max(revision, coalesce((
                SELECT max(revision) FROM group_watch_set WHERE group_id = ?1
            ), revision)) + 1
          WHERE group_id = ?1
          RETURNING revision",
        [group_id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn holds_lease(conn: &Connection, group_id: &GroupId, id: i64, now: i64) -> Result<bool, Error> {
    conn.query_row(
        "SELECT EXISTS (
            SELECT 1
              FROM group_watch_reader AS r
              JOIN group_watch_participant AS p
                ON p.group_id = r.group_id AND p.id = r.reader_id
              JOIN group_record AS g
                ON g.group_id = r.group_id
             WHERE r.group_id = ?1
               AND p.id = ?2
               AND p.expires_at > ?3
               AND g.lifecycle != 'closed'
         )",
        params![group_id.as_str(), id, now],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn lacks_reader(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
    now: i64,
) -> Result<bool, Error> {
    conn.query_row(
        concat!("SELECT ", group_seat_lacks_reader!()),
        params![group_id.as_str(), seat, now],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn readers(conn: &Connection, group_id: &GroupId, now: i64) -> Result<WatchLeaseStatus, Error> {
    let row = conn
        .query_row(
            "SELECT reader_id, stopped_at, released_at FROM group_watch_reader
              WHERE group_id = ?1",
            [group_id.as_str()],
            |row| Ok((row.get::<_, Option<i64>>(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(error::sql)?;
    let Some((reader_id, stopped_at, released_at)) = row else {
        return Ok(WatchLeaseStatus::default());
    };
    let mut query = conn
        .prepare(
            "SELECT id, seat, pid, heartbeat, expires_at FROM group_watch_participant
              WHERE group_id = ?1 AND (id = ?2 OR expires_at > ?3)
              ORDER BY id ASC",
        )
        .map_err(error::sql)?;
    let participants = query
        .query_map(params![group_id.as_str(), reader_id, now], participant)
        .map_err(error::sql)?;
    let mut status = WatchLeaseStatus {
        stopped_at,
        released_at,
        ..WatchLeaseStatus::default()
    };
    for row in participants {
        let entry = row.map_err(error::sql)?;
        if Some(entry.id) == reader_id {
            status.reader = Some(entry);
        } else {
            status.standbys.push(entry);
        }
    }
    Ok(status)
}

fn list(conn: &Connection, group_id: &GroupId) -> Result<Vec<WatchEntry>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT recipient, name, command, cwd, every, state, added_by, added_at,
                    last_read, last_result,
                    (SELECT count(*) FROM group_watch_handover
                      WHERE group_id = group_watch_set.group_id
                        AND seat = group_watch_set.recipient
                        AND probe = group_watch_set.name),
                    revision
               FROM group_watch_set
              WHERE group_id = ?1
              ORDER BY name ASC, recipient ASC",
        )
        .map_err(error::sql)?;
    stmt.query_map([group_id.as_str()], entry)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}
