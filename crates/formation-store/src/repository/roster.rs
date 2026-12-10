//! Applied roster records, separate from session bindings.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::roster::Workspace;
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
    /// Model, if specified.
    pub model: Option<String>,
    /// Effort, if specified.
    pub effort: Option<String>,
    /// Assignment record, if specified.
    pub record: Option<String>,
    /// Parent seat, if any.
    pub reports_to: Option<String>,
}

/// Read applied seats in a snapshot.
pub struct RosterRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
    pub(crate) details: bool,
    pub(crate) card: bool,
}

impl RosterRead<'_> {
    /// List seats in name order. Older rooms have no roster.
    pub fn seats(&self) -> Result<Vec<RosterSeat>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let query = if self.details {
            "SELECT name, role, workspace, reports_to, model, effort, record FROM roster_seat ORDER BY name"
        } else {
            "SELECT name, role, workspace, reports_to, NULL, NULL, NULL FROM roster_seat ORDER BY name"
        };
        let mut stmt = self.conn.prepare(query).map_err(error::sql)?;
        stmt.query_map([], |row| {
            Ok(RosterSeat {
                name: row.get(0)?,
                role: row.get(1)?,
                workspace: row.get(2)?,
                model: row.get(4)?,
                effort: row.get(5)?,
                record: row.get(6)?,
                reports_to: row.get(3)?,
            })
        })
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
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
        }
        .seats()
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
