//! Applied roster records, separate from session bindings.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashMap};

use crate::contract::roster::{Workspace, merge_workspaces, workspace_names};
use crate::error;

/// One applied seat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterSeat {
    /// Seat name.
    pub name: String,
    /// Role wire name.
    pub role: String,
    /// Workspace, if any.
    pub workspace: Option<String>,
    /// Ordered, deduplicated assigned workspaces for this seat.
    pub workspaces: Vec<String>,
    /// Model, if specified.
    pub model: Option<String>,
    /// Effort, if specified.
    pub effort: Option<String>,
    /// Assignment record, if specified.
    pub record: Option<String>,
    /// Parent seat, if any.
    pub reports_to: Option<String>,
}

impl RosterSeat {
    /// Ordered, deduplicated assigned workspaces, with `workspace` first when both occur.
    pub fn assigned_workspaces(&self) -> Vec<String> {
        merge_workspaces(self.workspace.as_deref(), Some(self.workspaces.as_slice()))
    }

    /// Borrowed view of the assigned workspaces: `workspace` first, then `workspaces` in order.
    ///
    /// Unlike [`Self::assigned_workspaces`] this does not deduplicate, so a name appears again
    /// when `workspaces` repeats it or the primary. Collect into a set, or test membership, when
    /// each name must count once.
    pub fn assigned_workspace_names(&self) -> impl Iterator<Item = &str> {
        workspace_names(self.workspace.as_deref(), Some(self.workspaces.as_slice()))
    }
}

/// Read applied seats in a snapshot.
pub struct RosterRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
    pub(crate) details: bool,
    pub(crate) card: bool,
    pub(crate) seat_workspaces: bool,
}

impl RosterRead<'_> {
    /// List seats in name order. Older rooms have no roster.
    pub fn seats(&self) -> Result<Vec<RosterSeat>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut extra = if self.seat_workspaces {
            load_seat_workspaces(self.conn)?
        } else {
            HashMap::new()
        };
        let query = if self.details {
            "SELECT name, role, workspace, reports_to, model, effort, record FROM roster_seat ORDER BY name"
        } else {
            "SELECT name, role, workspace, reports_to, NULL, NULL, NULL FROM roster_seat ORDER BY name"
        };
        let mut stmt = self.conn.prepare(query).map_err(error::sql)?;
        let rows: Vec<RosterSeat> = stmt
            .query_map([], |row| {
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

    /// Application time and seat, if recorded.
    pub fn application(&self) -> Result<Option<(i64, Option<String>)>, Error> {
        if !self.details {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT applied_at, applied_by FROM roster_application LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(error::sql)
    }

    /// Read repository metadata keyed by workspace name. Older rooms return an empty map.
    pub fn workspaces(&self) -> Result<BTreeMap<String, Workspace>, Error> {
        if !self.card {
            return Ok(BTreeMap::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT name, selector, repo, base FROM roster_workspace ORDER BY name ASC")
            .map_err(error::sql)?;
        let rows = stmt
            .query_map([], |row| {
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

    /// Read the roster values added for seat cards. Older rooms have no card metadata.
    pub fn card_context(&self, seat: &RosterSeat) -> Result<RosterCardContext, Error> {
        if !self.card {
            return Ok(RosterCardContext::default());
        }
        let (version, skill, house_rules) = self
            .conn
            .query_row(
                "SELECT version, skill, house_rules FROM roster_application LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(error::sql)?
            .unwrap_or_default();
        let crew = self
            .conn
            .query_row(
                "SELECT crew FROM roster_seat WHERE name = ?1",
                [&seat.name],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        let workspace = self
            .conn
            .query_row(
                "SELECT selector, repo, base FROM roster_workspace WHERE name = ?1",
                [seat.workspace.as_deref()],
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
            .prepare("SELECT to_seat FROM roster_route WHERE from_seat = ?1 ORDER BY to_seat")
            .map_err(error::sql)?;
        let recipients = routes
            .query_map([&seat.name], |row| row.get(0))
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

/// Roster metadata shown on a card, separate from the roster view.
#[derive(Default)]
pub struct RosterCardContext {
    /// Applied wire version, absent if an earlier build applied it.
    pub version: Option<u32>,
    /// Skill directory.
    pub skill: Option<String>,
    /// House-rules path.
    pub house_rules: Option<String>,
    /// The seat's crew.
    pub crew: Option<String>,
    /// The seat's repository context.
    pub workspace: Option<Workspace>,
    /// Outbound recipients in name order.
    pub recipients: Vec<String>,
}

/// Replace applied seats inside a room transaction.
pub struct RosterSeats<'a> {
    pub(crate) conn: &'a Connection,
}

impl RosterSeats<'_> {
    /// List seats in name order inside this write transaction.
    pub fn seats(&self) -> Result<Vec<RosterSeat>, Error> {
        RosterRead {
            conn: self.conn,
            available: true,
            details: true,
            card: true,
            seat_workspaces: true,
        }
        .seats()
    }

    /// Application time and seat inside this write transaction, if recorded.
    pub fn application(&self) -> Result<Option<(i64, Option<String>)>, Error> {
        RosterRead {
            conn: self.conn,
            available: true,
            details: true,
            card: true,
            seat_workspaces: true,
        }
        .application()
    }

    /// Record who applied the roster and when.
    pub fn stamp(&self, now: i64, seat: Option<&str>) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM roster_application", [])
            .map_err(error::sql)?;
        self.conn
            .execute(
                "INSERT INTO roster_application (applied_at, applied_by) VALUES (?1, ?2)",
                params![now, seat],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Replace the roster and record the format version and paths in the same transaction.
    pub fn apply(&self, roster: &crate::Roster, now: i64, seat: Option<&str>) -> Result<(), Error> {
        self.replace(roster)?;
        self.conn
            .execute("DELETE FROM roster_application", [])
            .map_err(error::sql)?;
        self.conn
            .execute(
                "INSERT INTO roster_application
                 (applied_at, applied_by, version, skill, house_rules)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![now, seat, roster.version, roster.skill, roster.house_rules],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Replace the roster's seats, routes and workspaces atomically.
    pub fn replace(&self, roster: &crate::Roster) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM roster_seat", [])
            .map_err(error::sql)?;
        self.conn
            .execute("DELETE FROM roster_seat_workspace", [])
            .map_err(error::sql)?;
        for seat in &roster.seats {
            self.conn
                .execute(
                    "INSERT INTO roster_seat
                     (name, role, workspace, reports_to, model, effort, record, crew)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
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
                        "INSERT INTO roster_seat_workspace (seat, position, workspace)
                         VALUES (?1, ?2, ?3)",
                        params![seat.name, position, workspace],
                    )
                    .map_err(error::sql)?;
            }
        }
        self.conn
            .execute("DELETE FROM roster_route", [])
            .map_err(error::sql)?;
        for route in &roster.routes {
            self.conn
                .execute(
                    "INSERT INTO roster_route (from_seat, to_seat) VALUES (?1, ?2)",
                    params![route.from, route.to],
                )
                .map_err(error::sql)?;
        }
        self.conn
            .execute("DELETE FROM roster_workspace", [])
            .map_err(error::sql)?;
        for (name, workspace) in &roster.workspaces {
            self.conn
                .execute(
                    "INSERT INTO roster_workspace (name, selector, repo, base)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![name, workspace.selector, workspace.repo, workspace.base],
                )
                .map_err(error::sql)?;
        }
        Ok(())
    }
}

fn load_seat_workspaces(conn: &Connection) -> Result<HashMap<String, Vec<String>>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT seat, workspace FROM roster_seat_workspace ORDER BY seat ASC, position ASC",
        )
        .map_err(error::sql)?;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(error::sql)?;
    for row in rows {
        let (seat, workspace) = row.map_err(error::sql)?;
        map.entry(seat).or_default().push(workspace);
    }
    Ok(map)
}
