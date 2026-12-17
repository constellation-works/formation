//! Offline validation of a proposed Formation roster.

use formation_store::RosterSeat;
use formation_store::contract;
use formation_store::contract::roster::Role;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use thiserror::Error;

/// Successful roster check. Counts describe a draft only.
#[derive(Debug, Serialize)]
pub struct Summary {
    /// Format version.
    pub version: u32,
    /// Unique seats in the draft.
    pub seats: usize,
    /// Unique directed routes.
    pub routes: usize,
}

/// A draft could not be used as a roster.
#[derive(Debug, Error)]
pub enum Error {
    /// Invalid wire document.
    #[error("invalid roster JSON: {0}")]
    Decode(#[from] formation_store::DecodeError),
    /// Parent seat is unknown.
    #[error("reports_to names an unknown seat")]
    UnknownParent,
    /// Reporting lines contain a cycle.
    #[error("reports_to forms a cycle")]
    ParentCycle,
    /// A seat takes the admiral's reserved name.
    #[error("seat name `admiral` is reserved for the operator, who is in every room already")]
    ReservedSeat,
    /// A seat name holds a character other than a letter, digit, hyphen or underscore.
    #[error(
        "invalid seat name {name:?} (use 1-{max} letters, digits, hyphens or underscores)",
        max = contract::MAX_IDENTIFIER_LEN
    )]
    InvalidSeatName {
        /// The rejected seat name.
        name: String,
    },
    /// A seat name is longer than the identifier bound.
    #[error(
        "seat name {name:?} is longer than {max} bytes; shorten it to {max} bytes or fewer",
        max = contract::MAX_IDENTIFIER_LEN
    )]
    SeatNameTooLong {
        /// The rejected seat name.
        name: String,
    },
    /// Two seats share a name.
    #[error("seat name {name:?} is used by more than one seat; seat names must be unique")]
    DuplicateSeat {
        /// The repeated seat name.
        name: String,
    },
    /// Unsupported schema or inconsistent draft entries.
    #[error("{0}")]
    Invalid(&'static str),
}

/// Names up an applied seat's `reports_to` chain, nearest first, before each is looked up.
///
/// A name no seat holds ends the chain after being yielded. A loop yields names again until the
/// roster's size, which every distinct link of a chain fits within.
pub(in crate::app) fn chain<'a>(
    roster: &'a [RosterSeat],
    seat: &'a RosterSeat,
) -> impl Iterator<Item = &'a str> {
    std::iter::successors(seat.reports_to.as_deref(), move |name| {
        roster
            .iter()
            .find(|entry| entry.name == *name)
            .and_then(|entry| entry.reports_to.as_deref())
    })
    .take(roster.len())
}

pub(super) fn validate(roster: &formation_store::Roster) -> Result<Summary, Error> {
    if !matches!(roster.version, 1..=3) {
        return Err(Error::Invalid("expected roster version 1, 2 or 3"));
    }
    validate_card_fields(roster)?;
    if roster.version == 1
        && roster
            .seats
            .iter()
            .any(|seat| seat.reports_to.is_some() || seat.role == Role::Advisor)
    {
        return Err(Error::Invalid(
            "version 1 does not support reports_to or advisor",
        ));
    }
    if roster.seats.is_empty() {
        return Err(Error::Invalid("expected at least one seat"));
    }
    let mut seats = HashSet::new();
    let mut captains = HashSet::new();
    for seat in &roster.seats {
        if !contract::identifier(&seat.name) {
            return Err(Error::InvalidSeatName {
                name: seat.name.clone(),
            });
        }
        if seat.name.len() > contract::MAX_IDENTIFIER_LEN {
            return Err(Error::SeatNameTooLong {
                name: seat.name.clone(),
            });
        }
        if !seats.insert(seat.name.as_str()) {
            return Err(Error::DuplicateSeat {
                name: seat.name.clone(),
            });
        }
        if seat.name == contract::ADMIRAL {
            return Err(Error::ReservedSeat);
        }
        if seat
            .workspace
            .as_deref()
            .is_some_and(|workspace| !contract::bounded_identifier(workspace))
        {
            return Err(Error::Invalid("invalid workspace identifier"));
        }
        if let Some(extra) = seat.workspaces.as_deref() {
            if extra.is_empty() {
                return Err(Error::Invalid("seat workspaces list cannot be empty"));
            }
            if extra
                .iter()
                .any(|workspace| !contract::bounded_identifier(workspace))
            {
                return Err(Error::Invalid("invalid workspace identifier"));
            }
        }
        if seat.role == Role::Captain {
            let assigned = seat.assigned_workspaces();
            if assigned.is_empty() {
                return Err(Error::Invalid("a captain needs a workspace"));
            }
            for workspace in assigned {
                if !captains.insert(workspace) {
                    return Err(Error::Invalid("a workspace has more than one captain"));
                }
            }
        }
    }
    let parents: HashMap<_, _> = roster
        .seats
        .iter()
        .map(|seat| (seat.name.as_str(), seat.reports_to.as_deref()))
        .collect();
    let mut complete = HashSet::new();
    for seat in &roster.seats {
        let mut visited = HashSet::new();
        let mut current = seat.name.as_str();
        while !complete.contains(current) {
            if !visited.insert(current) {
                return Err(Error::ParentCycle);
            }
            match parents.get(current).ok_or(Error::UnknownParent)? {
                Some(parent) => current = parent,
                None => break,
            }
        }
        complete.extend(visited);
    }
    let mut routes = HashSet::new();
    for route in &roster.routes {
        if !seats.contains(route.from.as_str()) || !seats.contains(route.to.as_str()) {
            return Err(Error::Invalid("a route names an unknown seat"));
        }
        if route.from == route.to || !routes.insert((&route.from, &route.to)) {
            return Err(Error::Invalid("expected distinct, unique directed routes"));
        }
    }
    Ok(Summary {
        version: roster.version,
        seats: seats.len(),
        routes: routes.len(),
    })
}

fn validate_card_fields(roster: &formation_store::Roster) -> Result<(), Error> {
    for path in [roster.skill.as_deref(), roster.house_rules.as_deref()]
        .into_iter()
        .flatten()
    {
        if !Path::new(path).is_absolute() || !one_line(path) {
            return Err(Error::Invalid(
                "skill and house_rules must be absolute paths on one line",
            ));
        }
    }
    if roster
        .seats
        .iter()
        .filter_map(|seat| seat.crew.as_deref())
        .any(|crew| !one_line(crew))
    {
        return Err(Error::Invalid("crew must be one line"));
    }
    for (name, workspace) in &roster.workspaces {
        if !contract::identifier(name) {
            return Err(Error::Invalid("invalid workspaces map key"));
        }
        if [&workspace.selector, &workspace.repo, &workspace.base]
            .into_iter()
            .flatten()
            .any(|value| !one_line(value))
        {
            return Err(Error::Invalid(
                "workspace repository values must be one line",
            ));
        }
    }
    Ok(())
}

fn one_line(value: &str) -> bool {
    !value.chars().any(char::is_control)
}
