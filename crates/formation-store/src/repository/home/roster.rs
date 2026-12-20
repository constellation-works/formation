//! Group-scoped applied roster records, routes and workspaces.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashMap};

use crate::contract::roster::{Workspace, merge_workspaces};
use crate::contract::{GroupId, GroupLifecycleState};
use crate::error;
use crate::error::Failure;
use crate::repository::roster::{RosterCardContext, RosterSeat};

/// Applied roster records visible in one group's snapshot.
pub struct GroupRosterRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
    pub(crate) has_unit: bool,
}

impl GroupRosterRead<'_> {
    /// List applied seats in this group in name order.
    pub fn seats(&self) -> Result<Vec<RosterSeat>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut extra = load_seat_workspaces(self.conn, self.group_id)?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name, role, workspace, reports_to, model, effort, record
                   FROM group_roster_seat
                  WHERE group_id = ?1
                  ORDER BY name ASC",
            )
            .map_err(error::sql)?;
        let rows: Vec<RosterSeat> = stmt
            .query_map([self.group_id.as_str()], |row| {
                let name: String = row.get(0)?;
                let workspace: Option<String> = row.get(2)?;
                Ok(RosterSeat {
                    name,
                    role: row.get(1)?,
                    workspace,
                    workspaces: Vec::new(),
                    model: row.get(4)?,
                    effort: row.get(5)?,
                    record: row.get(6)?,
                    reports_to: row.get(3)?,
                })
            })
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)?;
        Ok(rows
            .into_iter()
            .map(|mut seat| {
                let listed = extra.remove(&seat.name);
                seat.workspaces = merge_workspaces(seat.workspace.as_deref(), listed.as_deref());
                seat
            })
            .collect())
    }

    /// Application time and seat for this group, if recorded.
    pub fn application(&self) -> Result<Option<(i64, Option<String>)>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT applied_at, applied_by FROM group_roster_application
                  WHERE group_id = ?1",
                [self.group_id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(error::sql)
    }

    /// Read optional unit identifiers keyed by seat name strictly within this group.
    pub fn units(&self) -> Result<BTreeMap<String, String>, Error> {
        if !self.available || !self.has_unit {
            return Ok(BTreeMap::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name, unit FROM group_roster_seat
                  WHERE group_id = ?1 AND unit IS NOT NULL
                  ORDER BY name ASC",
            )
            .map_err(error::sql)?;
        let rows = stmt
            .query_map([self.group_id.as_str()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(error::sql)?;
        rows.collect::<Result<_, _>>().map_err(error::sql)
    }

    /// Read optional crew strings keyed by seat name strictly within this group.
    pub fn crews(&self) -> Result<BTreeMap<String, String>, Error> {
        if !self.available {
            return Ok(BTreeMap::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name, crew FROM group_roster_seat
                  WHERE group_id = ?1 AND crew IS NOT NULL
                  ORDER BY name ASC",
            )
            .map_err(error::sql)?;
        let rows = stmt
            .query_map([self.group_id.as_str()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(error::sql)?;
        rows.collect::<Result<_, _>>().map_err(error::sql)
    }

    /// Read repository metadata keyed by workspace name strictly within this group.
    pub fn workspaces(&self) -> Result<BTreeMap<String, Workspace>, Error> {
        if !self.available {
            return Ok(BTreeMap::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name, selector, repo, base FROM group_roster_workspace
                  WHERE group_id = ?1
                  ORDER BY name ASC",
            )
            .map_err(error::sql)?;
        let rows = stmt
            .query_map([self.group_id.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Workspace {
                        selector: row.get(1)?,
                        repo: row.get(2)?,
                        base: row.get(3)?,
                    },
                ))
            })
            .map_err(error::sql)?;
        rows.collect::<Result<_, _>>().map_err(error::sql)
    }

    /// Read roster values shown on a seat card strictly within this group.
    pub fn card_context(&self, seat: &RosterSeat) -> Result<RosterCardContext, Error> {
        if !self.available {
            return Ok(RosterCardContext::default());
        }
        let (version, skill, house_rules) = self
            .conn
            .query_row(
                "SELECT version, skill, house_rules FROM group_roster_application
                  WHERE group_id = ?1",
                [self.group_id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(error::sql)?
            .unwrap_or_default();
        let crew = self
            .conn
            .query_row(
                "SELECT crew FROM group_roster_seat WHERE group_id = ?1 AND name = ?2",
                params![self.group_id.as_str(), &seat.name],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        let workspace = self
            .conn
            .query_row(
                "SELECT selector, repo, base FROM group_roster_workspace
                  WHERE group_id = ?1 AND name = ?2",
                params![self.group_id.as_str(), seat.workspace.as_deref()],
                |row| {
                    Ok(Workspace {
                        selector: row.get(0)?,
                        repo: row.get(1)?,
                        base: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(error::sql)?;
        let mut routes = self
            .conn
            .prepare(
                "SELECT to_seat FROM group_roster_route
                  WHERE group_id = ?1 AND from_seat = ?2
                  ORDER BY to_seat ASC",
            )
            .map_err(error::sql)?;
        let recipients = routes
            .query_map(params![self.group_id.as_str(), &seat.name], |row| {
                row.get(0)
            })
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)?;
        Ok(RosterCardContext {
            version,
            skill,
            house_rules,
            crew,
            workspace,
            recipients,
        })
    }
}

/// Group-scoped roster mutations inside one write transaction.
pub struct GroupRosterSeats<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) lifecycle: GroupLifecycleState,
}

impl GroupRosterSeats<'_> {
    /// List applied seats in this group inside this write transaction.
    pub fn seats(&self) -> Result<Vec<RosterSeat>, Error> {
        GroupRosterRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
            has_unit: true,
        }
        .seats()
    }

    /// Read optional unit identifiers keyed by seat name inside this write transaction.
    pub fn units(&self) -> Result<BTreeMap<String, String>, Error> {
        GroupRosterRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
            has_unit: true,
        }
        .units()
    }

    /// Read optional crew strings keyed by seat name inside this write transaction.
    pub fn crews(&self) -> Result<BTreeMap<String, String>, Error> {
        GroupRosterRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
            has_unit: true,
        }
        .crews()
    }

    /// Application time and seat inside this write transaction, if recorded.
    pub fn application(&self) -> Result<Option<(i64, Option<String>)>, Error> {
        GroupRosterRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
            has_unit: true,
        }
        .application()
    }

    /// Insert or update one seat in this group's roster without touching other seats.
    pub fn upsert_seat(
        &self,
        seat: &RosterSeat,
        unit: Option<&str>,
        crew: Option<&str>,
    ) -> Result<(), Error> {
        if self.lifecycle == GroupLifecycleState::Suspended {
            return Err(Failure::GroupState(
                "cannot apply new assignments while group is suspended",
            )
            .into());
        }
        self.conn
            .execute(
                "INSERT INTO group_roster_seat
                    (group_id, name, role, workspace, reports_to, model, effort, record, crew, unit)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(group_id, name) DO UPDATE SET
                    role = excluded.role,
                    workspace = excluded.workspace,
                    reports_to = excluded.reports_to,
                    model = excluded.model,
                    effort = excluded.effort,
                    record = excluded.record,
                    crew = excluded.crew,
                    unit = excluded.unit",
                params![
                    self.group_id.as_str(),
                    seat.name,
                    seat.role,
                    seat.workspace,
                    seat.reports_to,
                    seat.model,
                    seat.effort,
                    seat.record,
                    crew,
                    unit,
                ],
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "DELETE FROM group_roster_seat_workspace WHERE group_id = ?1 AND seat = ?2",
                params![self.group_id.as_str(), seat.name],
            )
            .map_err(error::sql)?;
        for (index, workspace) in seat.assigned_workspaces().iter().enumerate() {
            let position = i64::try_from(index)
                .map_err(|_| error::procedure_state("workspace position overflow"))?;
            self.conn
                .execute(
                    "INSERT INTO group_roster_seat_workspace
                        (group_id, seat, position, workspace)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![self.group_id.as_str(), seat.name, position, workspace],
                )
                .map_err(error::sql)?;
        }
        Ok(())
    }

    /// Remove one seat and its workspace entries from this group's roster without touching other
    /// seats.
    pub fn remove_seat(&self, seat: &str) -> Result<(), Error> {
        if self.lifecycle == GroupLifecycleState::Suspended {
            return Err(Failure::GroupState(
                "cannot apply new assignments while group is suspended",
            )
            .into());
        }
        self.conn
            .execute(
                "DELETE FROM group_roster_seat_workspace WHERE group_id = ?1 AND seat = ?2",
                params![self.group_id.as_str(), seat],
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "DELETE FROM group_roster_seat WHERE group_id = ?1 AND name = ?2",
                params![self.group_id.as_str(), seat],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Update only the stored unit identifier on an existing seat in this group.
    pub fn set_unit(&self, seat: &str, unit: Option<&str>) -> Result<(), Error> {
        self.conn
            .execute(
                "UPDATE group_roster_seat SET unit = ?3 WHERE group_id = ?1 AND name = ?2",
                params![self.group_id.as_str(), seat, unit],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Record who applied the roster for this group and when.
    pub fn stamp(&self, now: i64, seat: Option<&str>) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO group_roster_application (group_id, applied_at, applied_by)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(group_id) DO UPDATE SET
                    applied_at = excluded.applied_at,
                    applied_by = excluded.applied_by",
                params![self.group_id.as_str(), now, seat],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Replace this group's roster and record the format version and paths atomically.
    pub fn apply(&self, roster: &crate::Roster, now: i64, seat: Option<&str>) -> Result<(), Error> {
        self.replace(roster)?;
        self.conn
            .execute(
                "INSERT INTO group_roster_application
                    (group_id, applied_at, applied_by, version, skill, house_rules)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(group_id) DO UPDATE SET
                    applied_at = excluded.applied_at,
                    applied_by = excluded.applied_by,
                    version = excluded.version,
                    skill = excluded.skill,
                    house_rules = excluded.house_rules",
                params![
                    self.group_id.as_str(),
                    now,
                    seat,
                    roster.version,
                    roster.skill,
                    roster.house_rules,
                ],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Replace this group's roster seats directly from [`RosterSeat`] records (supporting
    /// versioned platoon-command ranks) and stamp the application metadata atomically.
    pub fn apply_seats(
        &self,
        seats: &[RosterSeat],
        now: i64,
        seat: Option<&str>,
        version: Option<u32>,
    ) -> Result<(), Error> {
        self.replace_seats(seats)?;
        self.conn
            .execute(
                "INSERT INTO group_roster_application
                    (group_id, applied_at, applied_by, version, skill, house_rules)
                 VALUES (?1, ?2, ?3, ?4, NULL, NULL)
                 ON CONFLICT(group_id) DO UPDATE SET
                    applied_at = excluded.applied_at,
                    applied_by = excluded.applied_by,
                    version = excluded.version",
                params![self.group_id.as_str(), now, seat, version],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Replace this group's applied roster seats from [`RosterSeat`] records without touching
    /// other groups.
    ///
    /// This deletes every existing seat in the group (including seats absent from `seats`) and
    /// resets `crew` and `unit` to NULL; use [`Self::upsert_seat`] and [`Self::remove_seat`] when
    /// preserving roster state outside the supplied slice.
    pub fn replace_seats(&self, seats: &[RosterSeat]) -> Result<(), Error> {
        if self.lifecycle == GroupLifecycleState::Suspended {
            return Err(Failure::GroupState(
                "cannot apply new assignments while group is suspended",
            )
            .into());
        }
        self.conn
            .execute(
                "DELETE FROM group_roster_seat_workspace WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "DELETE FROM group_roster_seat WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        for seat in seats {
            self.conn
                .execute(
                    "INSERT INTO group_roster_seat
                        (group_id, name, role, workspace, reports_to, model, effort, record, crew)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)",
                    params![
                        self.group_id.as_str(),
                        seat.name,
                        seat.role,
                        seat.workspace,
                        seat.reports_to,
                        seat.model,
                        seat.effort,
                        seat.record,
                    ],
                )
                .map_err(error::sql)?;
            for (index, workspace) in seat.assigned_workspaces().iter().enumerate() {
                let position = i64::try_from(index)
                    .map_err(|_| error::procedure_state("workspace position overflow"))?;
                self.conn
                    .execute(
                        "INSERT INTO group_roster_seat_workspace
                            (group_id, seat, position, workspace)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![self.group_id.as_str(), seat.name, position, workspace],
                    )
                    .map_err(error::sql)?;
            }
        }
        Ok(())
    }

    /// Replace this group's seats, routes and workspaces atomically without touching other groups.
    pub fn replace(&self, roster: &crate::Roster) -> Result<(), Error> {
        if self.lifecycle == GroupLifecycleState::Suspended {
            return Err(Failure::GroupState(
                "cannot apply new assignments while group is suspended",
            )
            .into());
        }
        self.conn
            .execute(
                "DELETE FROM group_roster_seat_workspace WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "DELETE FROM group_roster_seat WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        for seat in &roster.seats {
            self.conn
                .execute(
                    "INSERT INTO group_roster_seat
                        (group_id, name, role, workspace, reports_to, model, effort, record, crew)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        self.group_id.as_str(),
                        seat.name,
                        seat.role.as_str(),
                        seat.workspace,
                        seat.reports_to,
                        seat.model,
                        seat.effort,
                        seat.record,
                        seat.crew,
                    ],
                )
                .map_err(error::sql)?;
            for (index, workspace) in seat.assigned_workspaces().iter().enumerate() {
                let position = i64::try_from(index)
                    .map_err(|_| error::procedure_state("workspace position overflow"))?;
                self.conn
                    .execute(
                        "INSERT INTO group_roster_seat_workspace
                            (group_id, seat, position, workspace)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![self.group_id.as_str(), seat.name, position, workspace],
                    )
                    .map_err(error::sql)?;
            }
        }
        self.conn
            .execute(
                "DELETE FROM group_roster_route WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        for route in &roster.routes {
            self.conn
                .execute(
                    "INSERT INTO group_roster_route (group_id, from_seat, to_seat)
                     VALUES (?1, ?2, ?3)",
                    params![self.group_id.as_str(), route.from, route.to],
                )
                .map_err(error::sql)?;
        }
        self.conn
            .execute(
                "DELETE FROM group_roster_workspace WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        for (name, workspace) in &roster.workspaces {
            self.conn
                .execute(
                    "INSERT INTO group_roster_workspace (group_id, name, selector, repo, base)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        self.group_id.as_str(),
                        name,
                        workspace.selector,
                        workspace.repo,
                        workspace.base,
                    ],
                )
                .map_err(error::sql)?;
        }
        Ok(())
    }
}

/// Load the deduplicated primary and additional workspace assignments for one seat from this
/// group's applied roster. Returns `None` when the seat is absent from the roster.
pub(super) fn seat_assigned_workspaces(
    conn: &Connection,
    group_id: &GroupId,
    seat: &str,
) -> Result<Option<Vec<String>>, Error> {
    let primary: Option<Option<String>> = conn
        .query_row(
            "SELECT workspace FROM group_roster_seat WHERE group_id = ?1 AND name = ?2",
            params![group_id.as_str(), seat],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?;
    let Some(primary) = primary else {
        return Ok(None);
    };
    let mut stmt = conn
        .prepare(
            "SELECT workspace FROM group_roster_seat_workspace
              WHERE group_id = ?1 AND seat = ?2
              ORDER BY position ASC",
        )
        .map_err(error::sql)?;
    let extra: Vec<String> = stmt
        .query_map(params![group_id.as_str(), seat], |row| row.get(0))
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)?;
    Ok(Some(merge_workspaces(primary.as_deref(), Some(&extra))))
}

fn load_seat_workspaces(
    conn: &Connection,
    group_id: &GroupId,
) -> Result<HashMap<String, Vec<String>>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT seat, workspace FROM group_roster_seat_workspace
              WHERE group_id = ?1
              ORDER BY seat ASC, position ASC",
        )
        .map_err(error::sql)?;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let rows = stmt
        .query_map([group_id.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(error::sql)?;
    for row in rows {
        let (seat, workspace) = row.map_err(error::sql)?;
        map.entry(seat).or_default().push(workspace);
    }
    Ok(map)
}
